mod keywords;
mod literals;
mod plan;

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{Context, Result, anyhow};
use h56m_pattern::Matcher;
use h56m_text::{Range, line_end, line_start, lines_after, lines_before};
use memchr::memmem;
use rayon::prelude::*;
use regex_automata::util::pool::Pool;
use regex_syntax::hir::Hir;

use keywords::Keywords;
use plan::{Anchors, Back, Chunk, Extent, LITERAL, Plan};

const CHUNK: usize = 1 << 16;
const FOLDED: [&str; 2] = ["\u{17f}", "\u{212a}"];
const FOLDED_BYTES: usize = 3;

#[derive(Default)]
struct Live {
    pass: u64,
    starts: Vec<usize>,
    windows: Vec<Range>,
    line: std::ops::Range<usize>,
}

#[derive(Default)]
struct Work {
    pass: u64,
    live: Vec<Live>,
    marked: Vec<usize>,
}

type Works = Pool<Work, Box<dyn Fn() -> Work + Send + Sync>>;

struct Marker {
    rule: usize,
    order: usize,
}

enum Seeds<'a> {
    Path,
    Starts(Vec<usize>),
    Windows(Vec<Range>),
    Anchors(&'a Anchors),
    Whole,
}

pub struct Matches {
    pub rule: usize,
    pub ranges: Vec<Range>,
}

pub struct Wanted {
    pub id: String,
    pub keywords: Vec<String>,
    pub regex: Option<Hir>,
    pub is_reported: bool,
}

pub trait Place {
    fn skips(&self, rule: usize) -> bool;
    fn covers(&self, rule: usize) -> Result<bool>;
}

pub struct Text<'a> {
    bytes: &'a [u8],
    folded: OnceLock<Vec<usize>>,
}

impl<'a> Text<'a> {
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            folded: OnceLock::new(),
        }
    }

    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    #[must_use]
    pub const fn is_long(&self) -> bool {
        self.bytes.len() > CHUNK
    }

    fn folded(&self) -> &[usize] {
        self.folded
            .get_or_init(|| by_chunk(self.bytes, FOLDED_BYTES - 1, folded_in).concat())
    }
}

struct Regex {
    matcher: Matcher,
    plan: OnceLock<Result<Plan, String>>,
}

impl Regex {
    fn of(hir: Hir) -> Self {
        Self {
            matcher: Matcher::of(hir),
            plan: OnceLock::new(),
        }
    }

    fn matcher(&self) -> Result<&Matcher> {
        self.matcher.check()?;
        Ok(&self.matcher)
    }
}

struct Rule {
    id: String,
    keywords: Vec<String>,
    regex: Option<Regex>,
}

impl Rule {
    fn plan<'a>(&self, regex: &'a Regex) -> Result<&'a Plan> {
        let build = || {
            Plan::new(regex.matcher.hir(), &self.keywords)
                .map_err(|error| format!("{}: {error:#}", self.id))
        };
        let plan = regex.plan.get_or_init(build);
        plan.as_ref().map_err(|error| anyhow!("{error}"))
    }
}

pub struct Search {
    rules: Vec<Rule>,
    keywords: Keywords,
    is_ascii: bool,
    longest: usize,
    markers: Vec<Vec<Marker>>,
    always: Vec<usize>,
    works: Works,
}

fn by_chunk<T: Send>(
    text: &[u8],
    reach: usize,
    read: impl Fn(usize, &[u8]) -> T + Send + Sync,
) -> Vec<T> {
    let read = |index: usize| {
        let at = index * CHUNK;
        read(at, &text[at..text.len().min(at + CHUNK + reach)])
    };
    let count = text.len().div_ceil(CHUNK);
    if count > 1 {
        (0..count).into_par_iter().map(read).collect()
    } else {
        (0..count).map(read).collect()
    }
}

fn lowered(text: &[u8]) -> Vec<u8> {
    let mut lowered = text.to_ascii_lowercase();
    let mut at = 0;
    for part in text.utf8_chunks() {
        for letter in part.valid().chars() {
            let place = at..at + letter.len_utf8();
            at = place.end;
            let mut lower = letter.to_lowercase();
            if let (Some(lower), None) = (lower.next(), lower.next())
                && lower.len_utf8() == place.len()
            {
                lower.encode_utf8(&mut lowered[place]);
            }
        }
        at += part.invalid().len();
    }
    lowered
}

fn folded_in(at: usize, chunk: &[u8]) -> Vec<usize> {
    if chunk.is_ascii() {
        return Vec::new();
    }
    let places = FOLDED
        .iter()
        .flat_map(|letter| memmem::find_iter(chunk, letter));
    let places = places.filter(|place| *place < CHUNK);
    places.map(|place| at + place).collect()
}

fn anchored(text: &[u8], folded: &[usize], all: &[&Anchors]) -> Vec<Vec<usize>> {
    let mut found: Vec<Vec<usize>> = all
        .iter()
        .map(|anchors| {
            let reach = anchors.reach + FOLDED_BYTES * LITERAL;
            let places = folded.iter();
            places
                .flat_map(|at| at.saturating_sub(reach)..=*at)
                .collect()
        })
        .collect();
    if all.is_empty() {
        return found;
    }
    let chunks = by_chunk(text, LITERAL - 1, |at, chunk| {
        let lowered = &chunk.to_ascii_lowercase();
        let chunk = Chunk { text, at, lowered };
        let each = all.iter().map(|anchors| {
            let mut starts = Vec::new();
            anchors.starts(&chunk, &mut starts);
            starts
        });
        each.collect::<Vec<_>>()
    });
    for chunk in chunks {
        for (found, starts) in found.iter_mut().zip(chunk) {
            found.extend(starts);
        }
    }
    found
}

fn is_border(text: &[u8], at: usize) -> bool {
    text.get(at).is_none_or(|byte| byte & 0xc0 != 0x80)
}

fn window(
    text: &[u8],
    (before, after): (Extent, Extent),
    keyword: std::ops::RangeInclusive<usize>,
) -> Range {
    Range {
        start: before.bytes.map_or_else(
            || lines_before(text, *keyword.start(), before.lines.unwrap_or(0)),
            |bytes| keyword.start().saturating_sub(bytes as usize),
        ),
        end: after.bytes.map_or_else(
            || lines_after(text, *keyword.end(), after.lines.unwrap_or(0)),
            |bytes| text.len().min(keyword.end() + bytes as usize),
        ),
    }
}

impl Live {
    fn offer(&mut self, text: &[u8], plan: &Plan, word: usize, at: usize) {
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
            Plan::Window(before, after) => self.widen(text, *before, *after, at),
        }
    }

    fn widen(&mut self, text: &[u8], before: Extent, after: Extent, at: usize) {
        if before.bytes.is_none() || after.bytes.is_none() {
            let last = self.windows.last_mut().filter(|_| self.line.contains(&at));
            if let Some(last) = last {
                if let Some(bytes) = before.bytes {
                    last.start = last.start.min(at.saturating_sub(bytes as usize));
                }
                if let Some(bytes) = after.bytes {
                    last.end = last.end.max(text.len().min(at + bytes as usize));
                }
                return;
            }
            self.line = line_start(text, at)..line_end(text, at);
        }
        self.windows.push(window(text, (before, after), at..=at));
    }

    fn offer_folded(&mut self, text: &[u8], plan: &Plan, longest: usize, at: usize) {
        let first = |reach: usize| at.saturating_sub(reach * FOLDED_BYTES);
        match plan {
            Plan::Whole | Plan::Anchors(_) => {}
            Plan::Starts(backs) => {
                let deepest = backs.iter().map(|found| found.back).max();
                self.starts
                    .extend(first(longest + deepest.unwrap_or(0))..=at);
            }
            Plan::Window(before, after) => {
                self.windows
                    .push(window(text, (*before, *after), first(longest)..=at));
            }
        }
    }

    fn seeds<'a>(&mut self, plan: &'a Plan) -> Seeds<'a> {
        match plan {
            Plan::Whole => Seeds::Whole,
            Plan::Anchors(anchors) => Seeds::Anchors(anchors),
            Plan::Starts(_) => Seeds::Starts(std::mem::take(&mut self.starts)),
            Plan::Window(..) => Seeds::Windows(merged(std::mem::take(&mut self.windows))),
        }
    }
}

fn merged(mut windows: Vec<Range>) -> Vec<Range> {
    windows.sort_unstable();
    windows.dedup_by(|next, last| {
        let touches = next.start <= last.end;
        if touches {
            last.end = last.end.max(next.end);
        }
        touches
    });
    windows
}

impl Work {
    fn enter(&mut self, rule: usize) -> &mut Live {
        let live = &mut self.live[rule];
        if live.pass != self.pass {
            live.pass = self.pass;
            live.starts.clear();
            live.windows.clear();
            live.line = 0..0;
            self.marked.push(rule);
        }
        live
    }
}

fn ranges_of(matcher: &Matcher, text: &[u8], mut starts: Vec<usize>) -> Vec<Range> {
    starts.retain(|start| is_border(text, *start));
    let matches = matcher.matches(text, &starts).into_iter();
    matches.map(|(start, end)| Range { start, end }).collect()
}

fn hunted(regex: &Regex, text: &[u8], seeds: Seeds<'_>) -> Result<Vec<Range>> {
    let within = |windows: Vec<Range>| {
        let matcher = regex.matcher()?;
        let windows = windows
            .into_iter()
            .filter(|window| matcher.is_match_in(text, window.start, window.end));
        let starts = windows.flat_map(|window| matcher.starts(text, window.start, window.end));
        Ok(ranges_of(matcher, text, starts.collect()))
    };
    match seeds {
        Seeds::Path => Ok(Vec::new()),
        Seeds::Whole | Seeds::Anchors(_) => within(vec![Range {
            start: 0,
            end: text.len(),
        }]),
        Seeds::Windows(windows) => within(windows),
        Seeds::Starts(starts) if starts.is_empty() => Ok(Vec::new()),
        Seeds::Starts(mut starts) => {
            starts.sort_unstable();
            starts.dedup();
            Ok(ranges_of(regex.matcher()?, text, starts))
        }
    }
}

impl Search {
    pub fn new(wanted: impl IntoIterator<Item = Wanted>) -> Result<Self> {
        let mut rules: Vec<Rule> = Vec::new();
        let mut words: Vec<String> = Vec::new();
        let mut ids: HashMap<String, usize> = HashMap::new();
        let mut markers: Vec<Vec<Marker>> = Vec::new();
        let mut always = Vec::new();
        for (rule, wanted) in wanted.into_iter().enumerate() {
            let Wanted {
                id,
                keywords,
                regex,
                is_reported,
            } = wanted;
            let keywords: Vec<String> = keywords
                .iter()
                .map(|word| String::from_utf8_lossy(&lowered(word.as_bytes())).into_owned())
                .collect();
            if is_reported {
                if keywords.iter().any(String::is_empty) || keywords.is_empty() {
                    always.push(rule);
                }
                for (order, word) in keywords.iter().enumerate() {
                    if word.is_empty() || keywords[..order].contains(word) {
                        continue;
                    }
                    let id = *ids.entry(word.clone()).or_insert_with(|| {
                        words.push(word.clone());
                        markers.push(Vec::new());
                        words.len() - 1
                    });
                    markers[id].push(Marker { rule, order });
                }
            }
            rules.push(Rule {
                id,
                keywords,
                regex: regex.map(Regex::of),
            });
        }
        let count = rules.len();
        Ok(Self {
            rules,
            is_ascii: words.iter().all(|word| word.is_ascii()),
            longest: words.iter().map(String::len).max().unwrap_or(0),
            keywords: Keywords::new(words)?,
            markers,
            always,
            works: Pool::new(Box::new(move || Work {
                live: std::iter::repeat_with(Live::default).take(count).collect(),
                ..Work::default()
            })),
        })
    }

    fn regex(&self, rule: usize) -> Result<&Regex> {
        let Rule { id, regex, .. } = &self.rules[rule];
        regex.as_ref().with_context(|| format!("{id} has no regex"))
    }

    pub fn matcher(&self, rule: usize) -> Result<&Matcher> {
        self.regex(rule)?.matcher()
    }

    pub fn matches_of(&self, rule: usize, text: &Text<'_>) -> Result<Vec<Range>> {
        let regex = self.regex(rule)?;
        let seeds = match self.rules[rule].plan(regex)? {
            Plan::Anchors(anchors) => {
                Seeds::Starts(anchored(text.bytes, text.folded(), &[anchors]).concat())
            }
            _ => Seeds::Whole,
        };
        hunted(regex, text.bytes, seeds)
    }

    fn words(&self, text: &[u8]) -> Vec<(usize, usize)> {
        let read = |offset: usize, chunk: &[u8]| {
            let mut found = Vec::new();
            let chunk = if self.is_ascii {
                chunk.to_ascii_lowercase()
            } else {
                lowered(chunk)
            };
            self.keywords.each(&chunk, |word, at| {
                if at < CHUNK {
                    found.push((word, offset + at));
                }
            });
            found
        };
        by_chunk(text, self.longest, read).concat()
    }

    fn clues(&self, text: &Text<'_>, place: &impl Place) -> Result<Vec<(usize, Seeds<'_>)>> {
        let Self { rules, .. } = self;
        let (folded, text) = (text.folded(), text.bytes);
        let words = self.words(text);
        let mut work = self.works.get();
        work.pass += 1;
        work.marked.clear();
        for (word, at) in words {
            for Marker { rule, order } in &self.markers[word] {
                if place.skips(*rule) {
                    continue;
                }
                let live = work.enter(*rule);
                if let Some(regex) = &rules[*rule].regex {
                    live.offer(text, rules[*rule].plan(regex)?, *order, at);
                }
            }
        }
        for rule in &self.always {
            if !place.skips(*rule) {
                work.enter(*rule);
            }
        }
        let Work { live, marked, .. } = &mut *work;
        marked.sort_unstable();
        let mut clues = Vec::with_capacity(marked.len());
        for id in marked {
            let (rule, live) = (&rules[*id], &mut live[*id]);
            let Some(regex) = &rule.regex else {
                clues.push((*id, Seeds::Path));
                continue;
            };
            if place.covers(*id)? {
                let plan = rule.plan(regex)?;
                for at in folded {
                    live.offer_folded(text, plan, self.longest, *at);
                }
                clues.push((*id, live.seeds(plan)));
            }
        }
        Ok(clues)
    }

    pub fn matches(&self, text: &Text<'_>, place: &impl Place) -> Result<Vec<Matches>> {
        let mut clues = self.clues(text, place)?;
        let anchors = clues.iter().filter_map(|(_, seeds)| match seeds {
            Seeds::Anchors(anchors) => Some(*anchors),
            _ => None,
        });
        let anchors: Vec<&Anchors> = anchors.collect();
        let mut starts = anchored(text.bytes, text.folded(), &anchors).into_iter();
        for (_, seeds) in &mut clues {
            if matches!(seeds, Seeds::Anchors(_)) {
                *seeds = Seeds::Starts(starts.next().unwrap_or_default());
            }
        }
        let hunt = |(rule, seeds): (usize, Seeds<'_>)| {
            let Some(regex) = &self.rules[rule].regex else {
                let ranges = Vec::new();
                return Ok(Some(Matches { rule, ranges }));
            };
            let ranges = hunted(regex, text.bytes, seeds)?;
            Ok((!ranges.is_empty()).then_some(Matches { rule, ranges }))
        };
        let found: Vec<Result<Option<Matches>>> = if text.is_long() {
            clues.into_par_iter().map(hunt).collect()
        } else {
            clues.into_iter().map(hunt).collect()
        };
        found.into_iter().filter_map(Result::transpose).collect()
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Result;
    use fastrand::Rng;
    use h56m_text::Range;
    use regex::bytes::Regex;

    use super::{CHUNK, Place, Plan, Search, Text, Wanted};

    const WORDS: [&[&str]; 5] = [
        &["key"],
        &["key", "token"],
        &["sk", "token"],
        &["sky", "k"],
        &["key", "a\nb"],
    ];
    const BEFORE: [&str; 13] = [
        "",
        "[a-z.]{0,3}",
        "[a-z]*",
        "[^\n]*",
        "[ \n]?",
        "[a-z]+[ \n]",
        "(?:x\n)?",
        "(?s:.{0,4})",
        "<[a-z ]{0,4}",
        "(?m:^)",
        "[sk]",
        "[xy]",
        "[a-z]*[sk]{2}",
    ];
    const AFTER: [&str; 9] = [
        "",
        "[a-z ]{0,5}[0-9]",
        "[^\n]*=[0-9]{2}",
        "[ \n]*=",
        "(?:\n[a-z]*)?",
        "[^=]*=",
        "=\n?[0-9]",
        "[ \n]{0,2}[xy]*",
        "(?m:$)",
    ];
    const PARTS: [&str; 24] = [
        "key", "token", "sk", "KEY", "s", "k", "\u{17f}", "\u{212a}", "\n", "\n", " ", " ", "=",
        "=", "1", "12", "x", "y", ".", "<", "a", "a\nb", "é", "abc",
    ];

    fn branch(random: &mut Rng, words: &[&str]) -> String {
        let before = random.choice(BEFORE).unwrap();
        let after = random.choice(AFTER).unwrap();
        let branch = format!("{before}(?:{}){after}", words.join("|"));
        if random.usize(..8) == 0 {
            format!("(?:{branch})+")
        } else {
            branch
        }
    }

    fn pattern(random: &mut Rng, words: &[&str]) -> String {
        let flag = random.choice(["", "(?i)"]).unwrap();
        let branches = 1 + random.usize(..2);
        let branches: Vec<String> = (0..branches).map(|_| branch(random, words)).collect();
        format!("{flag}(?:{})", branches.join("|"))
    }

    fn plain(regex: &Regex, text: &[u8]) -> Vec<Range> {
        let found = regex.find_iter(text).map(|one| Range {
            start: one.start(),
            end: one.end(),
        });
        found.collect()
    }

    struct Everywhere;

    impl Place for Everywhere {
        fn skips(&self, _rule: usize) -> bool {
            false
        }

        fn covers(&self, _rule: usize) -> Result<bool> {
            Ok(true)
        }
    }

    fn wanted(id: &str, pattern: &str, words: &[&str]) -> Wanted {
        Wanted {
            id: id.to_owned(),
            keywords: words.iter().map(|word| (*word).to_owned()).collect(),
            regex: Some(h56m_pattern::read(pattern).unwrap()),
            is_reported: true,
        }
    }

    struct Alone(Search);

    impl Alone {
        fn new(pattern: &str, words: &[&str]) -> Self {
            Self(Search::new([wanted("a", pattern, words)]).unwrap())
        }

        fn found(&self, text: &str) -> Vec<Range> {
            let found = self.0.matches(&Text::new(text.as_bytes()), &Everywhere);
            let found = found.unwrap().into_iter();
            found.flat_map(|found| found.ranges).collect()
        }

        fn kind(&self) -> usize {
            let rule = &self.0.rules[0];
            match rule.plan(rule.regex.as_ref().unwrap()).unwrap() {
                Plan::Starts(_) => 0,
                Plan::Anchors(_) => 1,
                Plan::Window(..) => 2,
                Plan::Whole => 3,
            }
        }
    }

    fn joined(random: &mut Rng, count: usize) -> String {
        (0..count).map(|_| random.choice(PARTS).unwrap()).collect()
    }

    #[test]
    fn a_rule_finds_what_its_regex_finds_in_the_whole_text() {
        let mut random = Rng::with_seed(17);
        let mut kinds = [0; 4];
        for _ in 0..1_500 {
            let words = WORDS[random.usize(..WORDS.len())];
            let pattern = pattern(&mut random, words);
            let regex = Regex::new(&pattern).unwrap();
            let alone = Alone::new(&pattern, words);
            for _ in 0..12 {
                let count = 1 + random.usize(..24);
                let text = joined(&mut random, count);
                let lowered = text.to_ascii_lowercase();
                let expected = if words.iter().any(|word| lowered.contains(word)) {
                    plain(&regex, text.as_bytes())
                } else {
                    Vec::new()
                };
                assert_eq!(alone.found(&text), expected, "{pattern:?} {text:?}");
                kinds[alone.kind()] += usize::from(!expected.is_empty());
            }
        }
        assert!(kinds.iter().all(|matched| *matched > 50), "{kinds:?}");
    }

    #[test]
    fn a_keyword_matches_in_any_case() {
        for (pattern, word, text) in [
            ("Пароль=[0-9]", "Пароль", "Пароль=1"),
            ("(?i)пароль=[0-9]", "пароль", "é ПАРОЛЬ=1"),
            ("(?i)é(?:key|ß)=[0-9]", "ÉKey", "x ékEY=1"),
            ("İd=[0-9]", "İD", "İd=1"),
            ("AKIA[0-9]", "AKIA", "AKIA1"),
        ] {
            let alone = Alone::new(pattern, &[word]);
            let expected = plain(&Regex::new(pattern).unwrap(), text.as_bytes());
            assert_eq!(expected.len(), 1, "{pattern}");
            assert_eq!(alone.found(text), expected, "{pattern}");
            let far = format!("{}{text}", "é".repeat(CHUNK / 2 - 1));
            assert_eq!(alone.found(&far).len(), 1, "{pattern}");
        }
        assert_eq!(Alone::new("x", &["Пароль"]).found("x парол"), []);
    }

    #[test]
    fn a_match_starts_at_its_first_character_whichever_keyword_comes_first() {
        for (pattern, words, text, start) in [
            (
                r"[a-z.]{0,3}(?:key|token)[^\n]*=[0-9]{4}",
                &["key", "token"][..],
                ["token and key=1234", "key and token=1234"],
                0,
            ),
            (
                r"[a-z]+\skey=[0-9]{4}",
                &["key"],
                ["abc\nkey=1234", "abc key=1234"],
                0,
            ),
            (
                "(?i)[a-z]*token=[0-9]",
                &["token"],
                ["-abto\u{212a}en=1 token", "-abtoken=1"],
                1,
            ),
        ] {
            let alone = Alone::new(pattern, words);
            for text in text {
                let found = alone.found(text);
                let whole = plain(&Regex::new(pattern).unwrap(), text.as_bytes());
                assert_eq!(found, whole, "{text}");
                assert_eq!(found[0].start, start, "{text}");
            }
        }
    }

    #[test]
    fn a_match_across_two_chunks_is_found() {
        for (pattern, words) in [
            ("[xy]key", &["key"][..]),
            ("[a-z]{0,3}key[ \n]*=[0-9]", &["key"]),
            ("[0-9]{2}<zq[0-9]", &["1"]),
            ("[^\n]*key[^\n]*=1", &["key"]),
            ("\u{17f}(?i:k)", &["key"]),
        ] {
            let regex = Regex::new(pattern).unwrap();
            let alone = Alone::new(pattern, words);
            for place in CHUNK - 12..CHUNK + 3 {
                let rest = "\n".repeat(CHUNK + 100);
                let text = format!("{}xkey =1 12<zq3 \u{17f}k{rest}", "\n".repeat(place));
                let expected = plain(&regex, text.as_bytes());
                assert_eq!(expected.len(), 1, "{pattern}");
                assert_eq!(alone.found(&text), expected, "{pattern} {place}");
            }
        }
    }

    struct Chosen<'a> {
        skipped: &'a [usize],
        uncovered: &'a [usize],
    }

    impl Place for Chosen<'_> {
        fn skips(&self, rule: usize) -> bool {
            self.skipped.contains(&rule)
        }

        fn covers(&self, rule: usize) -> Result<bool> {
            Ok(!self.uncovered.contains(&rule))
        }
    }

    #[test]
    fn the_place_and_the_report_flag_choose_the_rules_and_a_rule_without_regex_needs_its_keyword() {
        let named = |word: &str| Wanted {
            regex: None,
            ..wanted("named", "a", &[word])
        };
        let search = Search::new([
            wanted("plain", "key=[0-9]", &["key"]),
            named("key"),
            named("token"),
            Wanted {
                is_reported: false,
                ..wanted("part", "=[0-9]", &["key"])
            },
            wanted("any", "[0-9]", &[]),
        ])
        .unwrap();
        let text = Text::new(b"key=1");
        let found = |skipped: &[usize], uncovered: &[usize]| -> Vec<(usize, usize)> {
            let place = Chosen { skipped, uncovered };
            let found = search.matches(&text, &place).unwrap().into_iter();
            found.map(|one| (one.rule, one.ranges.len())).collect()
        };
        assert_eq!(found(&[], &[]), [(0, 1), (1, 0), (4, 1)]);
        assert_eq!(found(&[0], &[4]), [(1, 0)]);
        assert_eq!(
            search.matches_of(3, &text).unwrap(),
            [Range { start: 3, end: 5 }]
        );
        let refusal = search.matcher(1).unwrap_err();
        assert_eq!(refusal.to_string(), "named has no regex");
    }
}
