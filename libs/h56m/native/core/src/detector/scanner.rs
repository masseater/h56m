use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use anyhow::{Context as _, Result, anyhow};
use memchr::{memchr, memchr2, memmem, memrchr, memrchr2};
use rayon::prelude::*;
use regex_automata::util::pool::Pool;
use regex_syntax::hir::Hir;

use super::codec::{self, Segment};
use super::config::{Config, RuleConfig};
use super::keywords::Keywords;
use super::plan::{Back, Extent, Origin, Plan};
use crate::expr::{self, Constants, Expr, Facts, Scope, Value};
use crate::pattern::{self, Groups, Matcher};
use crate::text;

const ALLOW: [&str; 2] = ["betterleaks:allow", "gitleaks:allow"];
const FOLDED: [&str; 2] = ["\u{17f}", "\u{212a}"];
const FOLDED_REACH: usize = 12;
struct Lazy<T> {
    built: OnceLock<Result<T, String>>,
}

impl<T> Lazy<T> {
    const fn new() -> Self {
        Self {
            built: OnceLock::new(),
        }
    }

    fn get(&self, build: impl FnOnce() -> Result<T>) -> Result<&T> {
        self.built
            .get_or_init(|| build().map_err(|error| format!("{error:#}")))
            .as_ref()
            .map_err(|error| anyhow!("{error}"))
    }
}

struct Pattern {
    hir: Hir,
    plan: Plan,
    matcher: Lazy<Matcher>,
}

impl Pattern {
    fn matcher(&self) -> Result<&Matcher> {
        self.matcher.get(|| Matcher::new(&self.hir))
    }
}

#[derive(Debug, Clone, Copy)]
enum Window {
    Any,
    Lines(usize, usize),
    Cols(usize, usize),
}

impl Window {
    fn parse(value: &str) -> Option<Self> {
        if value.is_empty() {
            return Some(Self::Any);
        }
        let (mut lines, mut cols) = (None, (0, 0));
        for token in value.split(',') {
            let (before, after, distance) = match token.split_at_checked(1)? {
                ("-", rest) => (true, false, rest),
                ("+", rest) => (false, true, rest),
                _ => (true, true, token),
            };
            let digits = distance.trim_end_matches(['L', 'C']);
            if !digits.bytes().all(|digit| digit.is_ascii_digit()) {
                return None;
            }
            let amount: usize = digits.parse().ok()?;
            let (target, amount) = match &distance[digits.len()..] {
                "L" => (lines.get_or_insert((0, 0)), amount.saturating_sub(1)),
                "C" => (&mut cols, amount),
                _ => return None,
            };
            if before {
                target.0 = target.0.max(amount);
            }
            if after {
                target.1 = target.1.max(amount);
            }
        }
        Some(lines.map_or(Self::Cols(cols.0, cols.1), |(before, after)| {
            Self::Lines(before, after)
        }))
    }
}

struct Rule {
    config: RuleConfig,
    regex: Lazy<Pattern>,
    path: Lazy<Matcher>,
    filter: Option<usize>,
    prefilter: Option<usize>,
    components: Vec<(usize, Window, bool)>,
}

fn components_of(
    rule: &RuleConfig,
    index: &HashMap<String, usize>,
) -> Result<Vec<(usize, Window, bool)>> {
    rule.components
        .iter()
        .map(|component| {
            let within = &component.within;
            let window = Window::parse(within).with_context(|| {
                format!(
                    "{}: within {within:?} is not a distance, write digits and L for lines or C \
                     for bytes such as 5L or 200C, with - first for before the match or + for \
                     after it such as -2L,+10L",
                    rule.id
                )
            })?;
            Ok((index[&component.id], window, component.optional))
        })
        .collect()
}

impl Rule {
    const fn has_regex(&self) -> bool {
        !self.config.regex.is_empty()
    }

    fn pattern(&self) -> Result<&Pattern> {
        self.regex
            .get(|| {
                let hir = pattern::parse(&pattern::translated(&self.config.regex)?)?;
                Ok(Pattern {
                    plan: Plan::new(&hir, &self.config.keywords)?,
                    hir,
                    matcher: Lazy::new(),
                })
            })
            .with_context(|| self.config.id.clone())
    }

    fn covers_path(&self, path: &str) -> Result<bool> {
        if self.config.path.is_empty() {
            return Ok(true);
        }
        let matcher = self
            .path
            .get(|| Matcher::from_pattern(&self.config.path))
            .with_context(|| self.config.id.clone())?;
        Ok(matcher.is_match(path.as_bytes()))
    }
}

#[derive(Debug, Clone)]
pub struct Hit {
    rule: usize,
    pub secret: String,
    pub start: usize,
    pub end: usize,
    pub start_line: usize,
    pub end_line: usize,
    level: Option<String>,
    pub encoded: bool,
    decoded: bool,
    components: Vec<Self>,
}

impl Hit {
    fn same_primary(&self, other: &Self) -> bool {
        self.rule == other.rule
            && self.start == other.start
            && self.end == other.end
            && self.secret == other.secret
    }
}

#[derive(Default)]
struct Live {
    pass: u64,
    starts: Vec<usize>,
    windows: Vec<(usize, usize)>,
    line: (usize, usize),
}

struct Work {
    pass: u64,
    live: Vec<Live>,
    marked: Vec<usize>,
    lowered: Vec<u8>,
}

type Works = Pool<Work, Box<dyn Fn() -> Work + Send + Sync>>;

pub struct Scanner {
    rules: Vec<Rule>,
    keywords: Keywords,
    keyword_rules: Vec<Vec<(usize, usize)>>,
    always: Vec<usize>,
    prefilter: Option<usize>,
    filter: Option<usize>,
    prefilters: Vec<Expr>,
    filters: Vec<Expr>,
    max_decode_depth: usize,
    works: Works,
}

struct File<'a> {
    path: &'a str,
    raw: &'a str,
    place: Value,
    skipped: Vec<bool>,
}

impl File<'_> {
    fn skips(&self, rule: &Rule) -> bool {
        rule.prefilter.is_some_and(|index| self.skipped[index])
    }
}

struct Input<'a> {
    file: &'a File<'a>,
    current: &'a str,
    levels: &'a [Vec<Segment>],
    lowered: &'a [u8],
    folded: OnceCell<Vec<usize>>,
    fragment: OnceCell<Value>,
}

impl Input<'_> {
    fn folded(&self) -> &[usize] {
        self.folded.get_or_init(|| {
            FOLDED
                .iter()
                .flat_map(|c| memmem::find_iter(self.current.as_bytes(), c))
                .collect()
        })
    }
}

struct Programs<'a> {
    check: fn(&Expr) -> Result<()>,
    sources: Vec<(&'a str, String)>,
    index: HashMap<&'a str, usize>,
}

impl<'a> Programs<'a> {
    fn new(check: fn(&Expr) -> Result<()>) -> Self {
        Self {
            check,
            sources: Vec::new(),
            index: HashMap::new(),
        }
    }

    fn add(&mut self, source: &'a str, what: &str) -> Option<usize> {
        if source.trim().is_empty() {
            return None;
        }
        Some(*self.index.entry(source).or_insert_with(|| {
            self.sources.push((source, what.to_owned()));
            self.sources.len() - 1
        }))
    }

    fn compiled(self, constants: &mut Constants) -> Result<Vec<Expr>> {
        let parsed: Vec<Result<Expr>> = self
            .sources
            .par_iter()
            .map(|(source, what)| {
                let program = expr::parse(source);
                program
                    .and_then(|program| (self.check)(&program).map(|()| program))
                    .with_context(|| format!("invalid {what}"))
            })
            .collect();
        parsed
            .into_iter()
            .zip(&self.sources)
            .map(|(program, (_, what))| {
                let program = constants.fold(program?);
                program.with_context(|| format!("invalid {what}"))
            })
            .collect()
    }
}

struct Found<'a> {
    input: &'a Input<'a>,
    rule: &'a Rule,
    matcher: &'a Matcher,
    groups: &'a Groups,
    whole: codec::Range,
    full: &'a str,
    secret: &'a str,
    line: &'a str,
}

impl Facts for Found<'_> {
    fn get(&self, name: &str) -> Value {
        let current = self.input.current;
        let config = &self.rule.config;
        let codec::Range { start, end } = self.whole;
        match name {
            "secret" => Value::text(self.secret),
            "match" => Value::text(self.full),
            "line" => Value::text(self.line),
            "rule_id" => Value::text(&config.id),
            "description" => Value::text(&config.description),
            "confidence" => Value::text(&config.confidence),
            "context" => Value::text(""),
            "fragment_raw" => self
                .input
                .fragment
                .get_or_init(|| Value::text(current))
                .clone(),
            "match_start_idx" => Value::Int(start as i64),
            "match_end_idx" => Value::Int(end as i64),
            "captures" => {
                let found: BTreeMap<String, Arc<[u8]>> = self
                    .matcher
                    .names()
                    .enumerate()
                    .filter_map(|(i, name)| {
                        let (start, end) = self.groups.get(i).filter(|(a, b)| a < b)?;
                        Some((name?.to_owned(), Arc::from(&current.as_bytes()[start..end])))
                    })
                    .collect();
                Value::Captures((!found.is_empty()).then(|| Arc::new(found)))
            }
            "entropy" => Value::text(text::decimal(text::letter_entropy(self.secret))),
            "match_line_start_idx" => Value::Int(
                memrchr2(b'\r', b'\n', &current.as_bytes()[..start]).map_or(0, |n| n as i64 + 1),
            ),
            "match_line_end_idx" => Value::Int(
                memchr2(b'\r', b'\n', &current.as_bytes()[end..]).map_or(current.len(), |n| end + n)
                    as i64,
            ),
            _ => Value::Nil,
        }
    }
}

struct FoundPath<'a> {
    path: &'a str,
    rule: &'a Rule,
}

impl Facts for FoundPath<'_> {
    fn get(&self, name: &str) -> Value {
        let config = &self.rule.config;
        match name {
            "secret" | "line" | "fragment_raw" | "context" => Value::text(""),
            "match" => Value::text(format!("file detected: {}", self.path)),
            "rule_id" => Value::text(&config.id),
            "description" => Value::text(&config.description),
            "confidence" => Value::text(&config.confidence),
            "entropy" => Value::text("0"),
            "captures" => Value::Captures(Some(Arc::default())),
            "match_start_idx" | "match_end_idx" | "match_line_start_idx" | "match_line_end_idx" => {
                Value::Int(0)
            }
            _ => Value::Nil,
        }
    }
}

struct Graded<'a> {
    facts: &'a dyn Facts,
    level: Option<&'a str>,
}

impl Facts for Graded<'_> {
    fn get(&self, name: &str) -> Value {
        match (name, self.level) {
            ("confidence", Some(level)) => Value::text(level),
            _ => self.facts.get(name),
        }
    }
}

struct NoFacts;

impl Facts for NoFacts {
    fn get(&self, _name: &str) -> Value {
        Value::Nil
    }
}

fn line_start(text: &[u8], at: usize) -> usize {
    memrchr(b'\n', &text[..at]).map_or(0, |n| n + 1)
}

fn line_end(text: &[u8], at: usize) -> usize {
    memchr(b'\n', &text[at..]).map_or(text.len(), |n| at + n)
}

fn lines_before(text: &[u8], at: usize, lines: u64) -> usize {
    let mut start = line_start(text, at);
    for _ in 0..lines {
        if start == 0 {
            break;
        }
        start = line_start(text, start - 1);
    }
    start
}

fn lines_after(text: &[u8], at: usize, lines: u64) -> usize {
    let mut end = line_end(text, at);
    for _ in 0..lines {
        if end == text.len() {
            break;
        }
        end = line_end(text, end + 1);
    }
    end
}

fn line_number(text: &[u8], at: usize) -> usize {
    memchr::memchr_iter(b'\n', &text[..at]).count() + 1
}

impl Live {
    fn offer(&mut self, text: &[u8], plan: &Plan, word: usize, at: usize, len: usize) {
        match plan {
            Plan::Whole | Plan::Anchors(_) => {}
            Plan::Starts(backs) => {
                self.starts.extend(
                    backs
                        .iter()
                        .filter(|found| found.word == word)
                        .filter_map(|Back { back, .. }| at.checked_sub(*back)),
                );
            }
            Plan::Window(before, after) => self.widen(text, *before, *after, at, len),
        }
    }

    fn widen(&mut self, text: &[u8], before: Extent, after: Extent, at: usize, len: usize) {
        let same_line = (self.line.0..self.line.1).contains(&at);
        let last = self.windows.last().copied();
        if let (true, None, Some(_)) = (same_line, after.bytes, last) {
            return;
        }
        let start = match (before.bytes, last) {
            (Some(bytes), _) => at.saturating_sub(bytes as usize),
            (None, Some((start, _))) if same_line => start,
            _ => lines_before(text, at, before.lines.unwrap_or(0)),
        };
        let end = after.bytes.map_or_else(
            || lines_after(text, at + len, after.lines.unwrap_or(0)),
            |bytes| text.len().min(at + bytes as usize),
        );
        if before.bytes.is_none() || after.bytes.is_none() {
            self.line = (line_start(text, at), line_end(text, at));
        }
        match self.windows.last_mut() {
            Some(last) if start <= last.1 && end >= last.0 => {
                *last = (last.0.min(start), last.1.max(end));
            }
            _ => self.windows.push((start, end)),
        }
    }
}

fn merged(mut windows: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    windows.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(windows.len());
    for window in windows {
        match out.last_mut() {
            Some(last) if window.0 <= last.1 => last.1 = last.1.max(window.1),
            _ => out.push(window),
        }
    }
    out
}

struct Detection {
    component: bool,
    unchanged: OnceCell<bool>,
}

impl Scanner {
    pub fn new(config: Config) -> Result<Self> {
        let mut configs = config.rules;
        configs.sort_by_key(|rule| std::cmp::Reverse(rule.specificity));
        let index: HashMap<String, usize> = configs
            .iter()
            .enumerate()
            .map(|(i, rule)| (rule.id.clone(), i))
            .collect();
        let mut words = Vec::new();
        let mut ids: HashMap<String, usize> = HashMap::new();
        let mut keyword_rules: Vec<Vec<(usize, usize)>> = Vec::new();
        let mut always = Vec::new();
        for (i, rule) in configs.iter().enumerate() {
            if rule.keywords.iter().any(String::is_empty) || rule.keywords.is_empty() {
                always.push(i);
            }
            for (order, word) in rule.keywords.iter().enumerate() {
                if word.is_empty() || rule.keywords[..order].contains(word) {
                    continue;
                }
                let id = *ids.entry(word.clone()).or_insert_with(|| {
                    words.push(word.clone());
                    keyword_rules.push(Vec::new());
                    words.len() - 1
                });
                keyword_rules[id].push((i, order));
            }
        }
        let mut filters = Programs::new(expr::check_filter);
        let mut prefilters = Programs::new(expr::check_prefilter);
        let own: Vec<(Option<usize>, Option<usize>)> = configs
            .iter()
            .map(|rule| {
                let filter = filters.add(&rule.filter, &format!("filter of {}", rule.id));
                let what = format!("prefilter of {}", rule.id);
                (filter, prefilters.add(&rule.prefilter, &what))
            })
            .collect();
        let prefilter = prefilters.add(&config.prefilter, "prefilter");
        let filter = filters.add(&config.filter, "global filter");
        let mut constants = Constants::default();
        let filters = filters.compiled(&mut constants)?;
        let prefilters = prefilters.compiled(&mut constants)?;
        let rules = configs
            .into_iter()
            .zip(own)
            .map(|(config, (filter, prefilter))| {
                Ok(Rule {
                    components: components_of(&config, &index)?,
                    config,
                    regex: Lazy::new(),
                    path: Lazy::new(),
                    filter,
                    prefilter,
                })
            })
            .collect::<Result<Vec<Rule>>>()?;
        let count = rules.len();
        Ok(Self {
            keywords: Keywords::new(words)?,
            rules,
            keyword_rules,
            always,
            prefilter,
            filter,
            prefilters,
            filters,
            max_decode_depth: config.max_decode_depth,
            works: Pool::new(Box::new(move || Work {
                pass: 0,
                live: std::iter::repeat_with(Live::default).take(count).collect(),
                marked: Vec::new(),
                lowered: Vec::new(),
            })),
        })
    }

    pub fn id(&self, hit: &Hit) -> &str {
        &self.rules[hit.rule].config.id
    }

    pub fn description(&self, hit: &Hit) -> &str {
        &self.rules[hit.rule].config.description
    }

    pub fn names_file(&self, hit: &Hit) -> bool {
        !self.rules[hit.rule].has_regex()
    }

    pub fn confidence<'a>(&'a self, hit: &'a Hit) -> &'a str {
        hit.level
            .as_deref()
            .unwrap_or(&self.rules[hit.rule].config.confidence)
    }

    pub fn scan(&self, path: &str, raw: &str) -> Result<Vec<Hit>> {
        let place = Value::text(path);
        let skipped = self
            .prefilters
            .iter()
            .map(|prefilter| {
                let scope = Scope::new(&NoFacts, &place);
                expr::evaluate(prefilter, &scope).unwrap_or_else(|error| {
                    tracing::warn!(path, %error, "prefilter evaluation failed");
                    false
                })
            })
            .collect();
        let file = File {
            path,
            raw,
            place,
            skipped,
        };
        if self.prefilter.is_some_and(|index| file.skipped[index])
            || self.rules.iter().all(|rule| file.skips(rule))
        {
            return Ok(Vec::new());
        }
        let mut hits: Vec<Hit> = Vec::new();
        let mut current = String::new();
        let mut next = String::new();
        let mut levels: Vec<Vec<Segment>> = Vec::new();
        let mut work = self.works.get();
        for depth in 0..=self.max_decode_depth {
            let text = if depth == 0 { raw } else { &current };
            self.pass(&file, text, &levels, &mut work, &mut hits)?;
            if depth == self.max_decode_depth {
                break;
            }
            let segments = codec::decode(text, &mut next);
            if segments.is_empty() {
                break;
            }
            levels.push(segments);
            std::mem::swap(&mut current, &mut next);
        }
        Ok(self.reported(hits))
    }

    fn reported(&self, mut hits: Vec<Hit>) -> Vec<Hit> {
        if hits.is_empty() {
            return hits;
        }
        let components: HashSet<(usize, usize, usize, String)> = hits
            .iter()
            .flat_map(|hit| hit.components.iter())
            .map(|c| (c.rule, c.start, c.end, c.secret.clone()))
            .collect();
        let snapshot = hits.clone();
        hits.retain(|hit| {
            !components.contains(&(hit.rule, hit.start, hit.end, hit.secret.clone()))
                && !self.suppressed(hit, &snapshot)
        });
        hits
    }

    fn mark(&self, file: &File<'_>, text: &str, work: &mut Work) -> Result<()> {
        work.pass += 1;
        work.marked.clear();
        work.lowered.clear();
        work.lowered.extend_from_slice(text.as_bytes());
        work.lowered.make_ascii_lowercase();
        let (pass, live, marked) = (work.pass, &mut work.live, &mut work.marked);
        let mut enter = |live: &mut Live, i: usize| {
            if live.pass != pass {
                live.pass = pass;
                live.starts.clear();
                live.windows.clear();
                live.line = (0, 0);
                marked.push(i);
            }
        };
        let mut failure = None;
        self.keywords.each(&work.lowered, |id, at| {
            for (i, order) in &self.keyword_rules[id] {
                let rule = &self.rules[*i];
                if file.skips(rule) {
                    continue;
                }
                let live = &mut live[*i];
                enter(live, *i);
                if rule.has_regex() {
                    match rule.pattern() {
                        Ok(pattern) => live.offer(
                            text.as_bytes(),
                            &pattern.plan,
                            *order,
                            at,
                            self.keywords.word(id).len(),
                        ),
                        Err(error) => failure = Some(error),
                    }
                }
            }
        });
        for i in &self.always {
            if !file.skips(&self.rules[*i]) {
                enter(&mut live[*i], *i);
            }
        }
        marked.sort_unstable();
        failure.map_or(Ok(()), Err)
    }

    fn pass(
        &self,
        file: &File<'_>,
        current: &str,
        levels: &[Vec<Segment>],
        work: &mut Work,
        hits: &mut Vec<Hit>,
    ) -> Result<()> {
        self.mark(file, current, work)?;
        let input = Input {
            file,
            current,
            levels,
            lowered: &work.lowered,
            folded: OnceCell::new(),
            fragment: OnceCell::new(),
        };
        let earlier = hits.len();
        for &i in &work.marked {
            let rule = &self.rules[i];
            if rule.config.skip_report {
                continue;
            }
            if !rule.has_regex() {
                if levels.is_empty() {
                    hits.extend(self.path_only(i, &input)?);
                }
                continue;
            }
            let found = self.detect(i, &input, Some(hits), Some(&mut work.live[i]))?;
            for hit in found {
                let same = hits[..earlier]
                    .iter_mut()
                    .find(|other| !rule.components.is_empty() && other.same_primary(&hit));
                if let Some(same) = same {
                    same.components = hit.components;
                } else {
                    hits.push(hit);
                }
            }
        }
        Ok(())
    }

    fn overlap(&self, a: &Hit, b: &Hit) -> bool {
        self.rules[a.rule].has_regex()
            && self.rules[b.rule].has_regex()
            && a.start < b.end.max(b.start + 1)
            && b.start < a.end.max(a.start + 1)
    }

    fn suppressed(&self, hit: &Hit, prior: &[Hit]) -> bool {
        prior.iter().any(|owner| {
            let beats = |other: &Hit| {
                other.rule != hit.rule
                    && self.rules[other.rule].config.specificity
                        > self.rules[hit.rule].config.specificity
                    && self.overlap(other, hit)
                    && other.secret.contains(&hit.secret)
            };
            beats(owner) || owner.components.iter().any(beats)
        })
    }

    fn filtered(&self, rule: &Rule, facts: &dyn Facts, place: &Value) -> (bool, Option<String>) {
        let mut level = None;
        for index in [self.filter, rule.filter].into_iter().flatten() {
            let finding = Graded {
                facts,
                level: level.as_deref(),
            };
            let scope = Scope::new(&finding, place);
            let skip = expr::evaluate(&self.filters[index], &scope).unwrap_or_else(|error| {
                tracing::warn!(rule = %rule.config.id, %error, "filter evaluation failed");
                false
            });
            level = scope.confidence.take().or(level);
            if skip {
                return (true, level);
            }
        }
        (false, level)
    }

    fn path_only(&self, i: usize, input: &Input<'_>) -> Result<Option<Hit>> {
        let rule = &self.rules[i];
        let covered = !input.file.path.is_empty() && !rule.config.path.is_empty();
        if !covered || !rule.covers_path(input.file.path)? {
            return Ok(None);
        }
        let facts = FoundPath {
            path: input.file.path,
            rule,
        };
        let (skip, level) = self.filtered(rule, &facts, &input.file.place);
        Ok((!skip).then(|| Hit {
            rule: i,
            secret: String::new(),
            start: 0,
            end: 0,
            start_line: 1,
            end_line: 1,
            level,
            encoded: false,
            decoded: false,
            components: Vec::new(),
        }))
    }

    fn detect(
        &self,
        i: usize,
        input: &Input<'_>,
        prior: Option<&[Hit]>,
        live: Option<&mut Live>,
    ) -> Result<Vec<Hit>> {
        let rule = &self.rules[i];
        let mut out = Vec::new();
        if input.file.skips(rule) {
            return Ok(out);
        }
        if !rule.has_regex() {
            return Ok(self.path_only(i, input)?.into_iter().collect());
        }
        if !rule.covers_path(input.file.path)? {
            return Ok(out);
        }
        let detection = Detection {
            component: live.is_none(),
            unchanged: OnceCell::new(),
        };
        let pattern = rule.pattern()?;
        let mut next = 0;
        for start in candidates(pattern, input, live)? {
            if start >= next
                && input.current.is_char_boundary(start)
                && let Some(end) = pattern
                    .matcher()?
                    .end_of_match_at(input.current.as_bytes(), start)
            {
                next = end.max(start + 1);
                out.extend(self.hit(i, input, (start, end), &detection, prior)?);
            }
        }
        if detection.component || rule.components.is_empty() || out.is_empty() {
            return Ok(out);
        }
        self.with_components(rule, input, out)
    }

    fn hit(
        &self,
        i: usize,
        input: &Input<'_>,
        (ws, we): (usize, usize),
        detection: &Detection,
        prior: Option<&[Hit]>,
    ) -> Result<Option<Hit>> {
        let rule = &self.rules[i];
        let (raw, current) = (input.file.raw, input.current);
        let whole = codec::Range { start: ws, end: we };
        let near = input
            .levels
            .last()
            .and_then(|segments| codec::overlapping(segments, whole));
        if near.is_none() && !input.levels.is_empty() && !detection.component {
            let unchanged = if let Some(unchanged) = detection.unchanged.get() {
                *unchanged
            } else {
                let found = self.has_decoded_component(rule, input)?;
                *detection.unchanged.get_or_init(|| found)
            };
            if !unchanged {
                return Ok(None);
            }
        }
        let full = current[ws..we].trim_start_matches('\n');
        let start = we - full.len();
        let full = full.trim_end_matches('\n');
        let matched = if near.is_some() {
            whole
        } else {
            codec::Range {
                start,
                end: start + full.len(),
            }
        };
        let (original, encoded) = codec::to_original(input.levels, matched);
        let (start, end) = (original.start.min(raw.len()), original.end.min(raw.len()));
        let first = line_start(raw.as_bytes(), start);
        let last = line_end(raw.as_bytes(), end);
        let allowed = |mark: &str| memmem::find(&raw.as_bytes()[first..last], mark.as_bytes());
        if ALLOW.iter().any(|mark| allowed(mark).is_some()) {
            return Ok(None);
        }
        let matcher = rule.pattern()?.matcher()?;
        let groups = matcher.groups(current.as_bytes(), ws, we);
        let secret = secret_of(rule, &groups, current, full);
        let mut hit = Hit {
            rule: i,
            secret: secret.to_owned(),
            start,
            end,
            start_line: 0,
            end_line: 0,
            level: None,
            encoded,
            decoded: near.is_some(),
            components: Vec::new(),
        };
        if prior.is_some_and(|prior| self.suppressed(&hit, prior)) {
            return Ok(None);
        }
        let line = match near {
            Some(near) => codec::current_line(near, current),
            None if encoded => {
                &current[line_start(current.as_bytes(), matched.start)
                    ..line_end(current.as_bytes(), matched.end)]
            }
            None => &raw[first..raw.len().min(last + 1)],
        };
        let facts = Found {
            input,
            rule,
            matcher,
            groups: &groups,
            whole,
            full,
            secret,
            line,
        };
        let (skip, level) = self.filtered(rule, &facts, &input.file.place);
        if skip {
            return Ok(None);
        }
        hit.level = level;
        hit.start_line = line_number(raw.as_bytes(), start);
        hit.end_line = line_number(raw.as_bytes(), end.max(start));
        Ok(Some(hit))
    }

    fn has_decoded_component(&self, rule: &Rule, input: &Input<'_>) -> Result<bool> {
        let Some(segments) = input.levels.last() else {
            return Ok(false);
        };
        for (i, _, _) in &rule.components {
            let component = &self.rules[*i];
            if !component.has_regex()
                || input.file.skips(component)
                || !component.covers_path(input.file.path)?
            {
                continue;
            }
            let pattern = component.pattern()?;
            let mut next = 0;
            for start in candidates(pattern, input, None)? {
                if start < next {
                    continue;
                }
                let Some(end) = pattern
                    .matcher()?
                    .end_of_match_at(input.current.as_bytes(), start)
                else {
                    continue;
                };
                if codec::overlapping(segments, codec::Range { start, end }).is_some() {
                    return Ok(true);
                }
                next = end.max(start + 1);
            }
        }
        Ok(false)
    }

    fn with_components(
        &self,
        rule: &Rule,
        input: &Input<'_>,
        primary: Vec<Hit>,
    ) -> Result<Vec<Hit>> {
        let found: Vec<Vec<Hit>> = rule
            .components
            .iter()
            .map(|(c, _, _)| self.detect(*c, input, None, None))
            .collect::<Result<_>>()?;
        Ok(primary
            .into_iter()
            .filter_map(|mut primary| {
                let mut new = input.levels.is_empty() || primary.decoded;
                for ((_, window, optional), candidates) in rule.components.iter().zip(&found) {
                    let near: Vec<Hit> = candidates
                        .iter()
                        .filter(|c| within(input.file.raw.len(), &primary, c, *window))
                        .cloned()
                        .collect();
                    if near.is_empty() && !optional {
                        return None;
                    }
                    new |= near.iter().any(|c| c.decoded);
                    primary.components.extend(near);
                }
                new.then_some(primary)
            })
            .collect())
    }
}

fn candidates(pattern: &Pattern, input: &Input<'_>, live: Option<&mut Live>) -> Result<Vec<usize>> {
    let text = input.current.as_bytes();
    let mut starts = match (&pattern.plan, live) {
        (Plan::Anchors(anchors), _) => {
            let mut starts = Vec::new();
            for at in input.folded() {
                starts.extend(at.saturating_sub(anchors.reach + FOLDED_REACH)..=*at);
            }
            anchors.literals.each(input.lowered, |id, at| {
                for origin in &anchors.origins[id] {
                    match origin {
                        Origin::Exactly(back) => starts.extend(at.checked_sub(*back)),
                        Origin::Within(back, first) => starts.extend(
                            (at.saturating_sub(*back)..at).filter(|at| first.contains(&text[*at])),
                        ),
                    }
                }
            });
            starts
        }
        (Plan::Starts(_), Some(live)) => std::mem::take(&mut live.starts),
        (Plan::Window(..), Some(live)) => {
            let matcher = pattern.matcher()?;
            return Ok(merged(std::mem::take(&mut live.windows))
                .into_iter()
                .filter(|(start, end)| matcher.is_match_in(text, *start, *end))
                .flat_map(|(start, end)| matcher.starts(text, start, end))
                .collect());
        }
        _ => {
            let matcher = pattern.matcher()?;
            return Ok(if matcher.is_match(text) {
                matcher.starts(text, 0, text.len())
            } else {
                Vec::new()
            });
        }
    };
    starts.sort_unstable();
    starts.dedup();
    Ok(starts)
}

fn secret_of<'a>(rule: &Rule, groups: &Groups, current: &'a str, full: &'a str) -> &'a str {
    let count = groups.len();
    if count == 1 {
        return full;
    }
    if rule.config.value_group > 0 {
        return groups
            .get(rule.config.value_group)
            .map_or("", |(start, end)| &current[start..end]);
    }
    (1..count)
        .filter_map(|group| groups.get(group))
        .find(|(start, end)| start < end)
        .map_or(full, |(start, end)| &current[start..end])
}

fn within(len: usize, primary: &Hit, component: &Hit, window: Window) -> bool {
    match window {
        Window::Any => true,
        Window::Lines(before, after) => {
            component.start_line + before >= primary.start_line
                && component.start_line <= primary.end_line + after
        }
        Window::Cols(before, after) => {
            component.start >= primary.start.saturating_sub(before)
                && component.start < (primary.end + after).min(len)
        }
    }
}
