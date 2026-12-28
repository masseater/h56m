use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::ptr;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;

use super::codec::{self, Range, Segment};
use super::facts::{Found, FoundPath, Graded};
use super::lines::{Lines, line_end, line_start};
use super::owners::Owners;
use super::rules::{Regex, Rule, Rules, Window};
use super::survey::{Matches, Place, folded, matches_of};
use crate::expr::{self, Facts, Scope, Value};
use crate::pattern::Groups;

#[derive(Debug)]
struct Near {
    hits: Rc<[Hit]>,
    range: std::ops::Range<usize>,
}

#[derive(Debug)]
pub struct Hit {
    pub rule: usize,
    pub secret: Arc<[u8]>,
    pub start: usize,
    pub end: usize,
    pub start_line: usize,
    pub end_line: usize,
    pub level: Option<String>,
    pub encoded: bool,
    decoded: bool,
    components: Vec<Near>,
}

impl Hit {
    pub const fn found(rule: usize, secret: Arc<[u8]>, start: usize, end: usize) -> Self {
        Self {
            rule,
            secret,
            start,
            end,
            start_line: 1,
            end_line: 1,
            level: None,
            encoded: false,
            decoded: false,
            components: Vec::new(),
        }
    }
}

struct Level<'a> {
    current: &'a [u8],
    decodings: &'a [Vec<Segment>],
    folded: OnceCell<Vec<usize>>,
    fragment: OnceCell<Value>,
}

impl Level<'_> {
    fn decoded_near(&self, range: Range) -> Option<Range> {
        codec::overlapping(self.decodings.last()?, range)
    }

    fn matches_of(&self, rule: &Rule, regex: &Regex) -> Result<Vec<Range>> {
        let folded = self.folded.get_or_init(|| folded(self.current));
        matches_of(rule, regex, self.current, folded)
    }
}

pub struct Judge<'a> {
    pub rules: &'a Rules,
    pub place: &'a Place<'a>,
    pub path: Value,
    pub raw: &'a [u8],
    pub lines: OnceCell<Lines<'a>>,
    pub hits: Vec<Hit>,
    pub owners: Owners,
}

impl<'a> Judge<'a> {
    fn lines(&self) -> &Lines<'a> {
        self.lines.get_or_init(|| Lines::new(self.raw))
    }

    pub fn judge(
        &mut self,
        current: &[u8],
        decodings: &[Vec<Segment>],
        matches: Vec<Matches>,
    ) -> Result<()> {
        let level = Level {
            current,
            decodings,
            folded: OnceCell::new(),
            fragment: OnceCell::new(),
        };
        let earlier = self.hits.len();
        for Matches { rule: id, ranges } in matches {
            let rule = &self.rules.all[id];
            if let Some(regex) = &rule.regex {
                let hits = self.primary(id, rule, regex, &level, ranges)?;
                self.keep(id, rule, hits, earlier);
            } else if decodings.is_empty() {
                let hit = self.named(id, rule)?;
                self.hits.extend(hit);
            }
        }
        Ok(())
    }

    fn keep(&mut self, id: usize, rule: &Rule, mut hits: Vec<Hit>, earlier: usize) {
        let mut is_replaced = false;
        if !rule.components.is_empty() && earlier > 0 {
            let place_of = |hit: &Hit| (hit.start, hit.end, Arc::clone(&hit.secret));
            let known = self.hits[..earlier].iter().enumerate().rev();
            let known: HashMap<_, usize> = known
                .filter(|(_, hit)| hit.rule == id)
                .map(|(at, hit)| (place_of(hit), at))
                .collect();
            hits.retain_mut(|hit| {
                let same = known.get(&place_of(hit));
                if let Some(at) = same {
                    self.hits[*at].components = std::mem::take(&mut hit.components);
                    is_replaced = true;
                }
                same.is_none()
            });
        }
        if is_replaced {
            self.hits.append(&mut hits);
            self.owners = Owners::default();
            for hits in self.hits.chunk_by(|one, other| one.rule == other.rule) {
                claim(&mut self.owners, self.rules, hits);
            }
        } else {
            claim(&mut self.owners, self.rules, &hits);
            self.hits.append(&mut hits);
        }
    }

    pub fn reported(self) -> Vec<Hit> {
        let Self {
            rules,
            hits,
            owners,
            ..
        } = self;
        let hidden: HashSet<_> = attached(&hits)
            .map(|hit| (hit.rule, hit.start, hit.end, &*hit.secret))
            .collect();
        let is_reported = |hit: &Hit| {
            let rule = &rules.all[hit.rule];
            let place = (hit.rule, hit.start, hit.end, &*hit.secret);
            let is_beaten = rule.regex.is_some() && owners.beat(rule.config.specificity, hit);
            !is_beaten && !hidden.contains(&place)
        };
        let reported: Vec<bool> = hits.iter().map(is_reported).collect();
        let hits = hits.into_iter().zip(reported);
        hits.filter_map(|(hit, is_reported)| is_reported.then_some(hit))
            .collect()
    }

    fn filtered(&self, rule: &Rule, facts: &dyn Facts) -> (bool, Option<String>) {
        let mut level = None;
        for index in [self.rules.filter, rule.filter].into_iter().flatten() {
            let finding = Graded {
                facts,
                level: level.as_deref(),
            };
            let scope = Scope::new(&finding, &self.path);
            let skip = expr::evaluate(&self.rules.filters[index], &scope).unwrap_or_else(|error| {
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

    fn named(&self, id: usize, rule: &Rule) -> Result<Option<Hit>> {
        if !self.place.is_named_by(rule)? {
            return Ok(None);
        }
        let facts = FoundPath {
            path: self.place.path,
            config: &rule.config,
        };
        let (skip, level) = self.filtered(rule, &facts);
        Ok((!skip).then(|| Hit {
            level,
            ..Hit::found(id, Arc::default(), 0, 0)
        }))
    }

    fn primary(
        &self,
        id: usize,
        rule: &Rule,
        regex: &Regex,
        level: &Level<'_>,
        mut ranges: Vec<Range>,
    ) -> Result<Vec<Hit>> {
        let is_unchanged = |range: &Range| level.decoded_near(*range).is_none();
        if !level.decodings.is_empty()
            && ranges.iter().any(is_unchanged)
            && !self.has_decoded_component(rule, level)?
        {
            ranges.retain(|range| !is_unchanged(range));
        }
        let hits = ranges.into_iter().filter_map(|range| {
            let is_beaten = |hit: &Hit| self.owners.beat(rule.config.specificity, hit);
            self.hit(id, rule, regex, level, range, is_beaten)
                .transpose()
        });
        let hits = hits.collect::<Result<Vec<Hit>>>()?;
        if rule.components.is_empty() || hits.is_empty() {
            return Ok(hits);
        }
        self.with_components(rule, level, hits)
    }

    fn hit(
        &self,
        id: usize,
        rule: &Rule,
        regex: &Regex,
        level: &Level<'_>,
        whole: Range,
        is_beaten: impl Fn(&Hit) -> bool,
    ) -> Result<Option<Hit>> {
        let (raw, current) = (self.raw, level.current);
        let near = level.decoded_near(whole);
        let inner = without_breaks(current, whole);
        let matched = if near.is_some() { whole } else { inner };
        let (original, encoded) = codec::to_original(level.decodings, matched);
        let (start, end) = (original.start.min(raw.len()), original.end.min(raw.len()));
        let matcher = regex.matcher()?;
        let groups = matcher.groups(current, whole.start, whole.end);
        let full = &current[inner.start..inner.end];
        let secret = Arc::from(secret_of(rule, &groups, current, full));
        let mut hit = Hit {
            encoded,
            decoded: near.is_some(),
            ..Hit::found(id, secret, start, end)
        };
        if is_beaten(&hit) {
            return Ok(None);
        }
        let line = || match near {
            Some(near) => codec::current_line(near, current),
            None if encoded => {
                &current[line_start(current, matched.start)..line_end(current, matched.end)]
            }
            None => &raw[line_start(raw, start)..raw.len().min(line_end(raw, end) + 1)],
        };
        let facts = Found {
            current,
            fragment: &level.fragment,
            config: &rule.config,
            matcher,
            groups: &groups,
            whole,
            full,
            secret: &hit.secret,
            line: &line,
        };
        let (skip, level) = self.filtered(rule, &facts);
        if skip {
            return Ok(None);
        }
        hit.level = level;
        hit.start_line = self.lines().number(start);
        hit.end_line = self.lines().number(end.max(start));
        Ok(Some(hit))
    }

    fn has_decoded_component(&self, rule: &Rule, level: &Level<'_>) -> Result<bool> {
        for component in &rule.components {
            let rule = &self.rules.all[component.rule];
            let Some(regex) = &rule.regex else {
                continue;
            };
            if !self.place.skips(rule)
                && rule.covers_path(self.place.path)?
                && level
                    .matches_of(rule, regex)?
                    .iter()
                    .any(|range| level.decoded_near(*range).is_some())
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn component(&self, id: usize, level: &Level<'_>) -> Result<Rc<[Hit]>> {
        let rule = &self.rules.all[id];
        if self.place.skips(rule) {
            return Ok(Rc::default());
        }
        let Some(regex) = &rule.regex else {
            return Ok(self.named(id, rule)?.into_iter().collect());
        };
        if !rule.covers_path(self.place.path)? {
            return Ok(Rc::default());
        }
        let hits = level
            .matches_of(rule, regex)?
            .into_iter()
            .filter_map(|range| {
                self.hit(id, rule, regex, level, range, |_| false)
                    .transpose()
            });
        hits.collect()
    }

    fn with_components(
        &self,
        rule: &Rule,
        level: &Level<'_>,
        mut primary: Vec<Hit>,
    ) -> Result<Vec<Hit>> {
        let mut found = Vec::with_capacity(rule.components.len());
        for component in &rule.components {
            let hits = self.component(component.rule, level)?;
            let decoded = hits.iter().enumerate().filter(|(_, hit)| hit.decoded);
            let decoded: Vec<usize> = decoded.map(|(at, _)| at).collect();
            found.push((component, hits, decoded));
        }
        primary.retain_mut(|primary| {
            let mut is_new = level.decodings.is_empty() || primary.decoded;
            for (component, hits, decoded) in &found {
                let range = within(self.raw.len(), primary, hits, component.window);
                if range.is_empty() && !component.is_optional {
                    return false;
                }
                let next = decoded.partition_point(|at| *at < range.start);
                is_new |= decoded.get(next).is_some_and(|at| range.contains(at));
                let hits = Rc::clone(hits);
                primary.components.push(Near { hits, range });
            }
            is_new
        });
        Ok(primary)
    }
}

fn attached(hits: &[Hit]) -> impl Iterator<Item = &Hit> {
    let mut near: Vec<&Near> = hits.iter().flat_map(|hit| &hit.components).collect();
    near.sort_unstable_by_key(|near| (near.hits.as_ptr(), near.range.start));
    let mut known = (ptr::null(), 0);
    near.into_iter().flat_map(move |Near { hits, range }| {
        if known.0 != hits.as_ptr() {
            known = (hits.as_ptr(), 0);
        }
        let start = range.start.max(known.1);
        known.1 = range.end.max(start);
        &hits[start..known.1]
    })
}

fn claim(owners: &mut Owners, rules: &Rules, hits: &[Hit]) {
    let mut by_rule: Vec<(usize, Vec<&Hit>)> = Vec::new();
    for hit in hits.iter().chain(attached(hits)) {
        match by_rule.iter_mut().find(|(rule, _)| *rule == hit.rule) {
            Some((_, hits)) => hits.push(hit),
            None => by_rule.push((hit.rule, vec![hit])),
        }
    }
    for (rule, hits) in by_rule {
        let rule = &rules.all[rule];
        if rule.regex.is_some() && rule.config.specificity > rules.least_specific {
            owners.add(rule.config.specificity, hits);
        }
    }
}

fn without_breaks(text: &[u8], range: Range) -> Range {
    let found = &text[range.start..range.end];
    let is_text = |byte: &u8| *byte != b'\n';
    let start = found.iter().position(is_text).unwrap_or(found.len());
    let end = found.iter().rposition(is_text).map_or(start, |at| at + 1);
    Range {
        start: range.start + start,
        end: range.start + end,
    }
}

fn secret_of<'a>(rule: &Rule, groups: &Groups, current: &'a [u8], full: &'a [u8]) -> &'a [u8] {
    let count = groups.len();
    if count == 1 {
        return full;
    }
    if rule.config.value_group > 0 {
        return groups
            .get(rule.config.value_group)
            .map_or(&[], |(start, end)| &current[start..end]);
    }
    (1..count)
        .filter_map(|group| groups.get(group))
        .find(|(start, end)| start < end)
        .map_or(full, |(start, end)| &current[start..end])
}

fn within(len: usize, primary: &Hit, found: &[Hit], window: Window) -> std::ops::Range<usize> {
    let (start, end) = match window {
        Window::Any => (0, found.len()),
        Window::Lines(before, after) => {
            let first = primary.start_line.saturating_sub(before);
            let last = primary.end_line.saturating_add(after);
            (
                found.partition_point(|hit| hit.start_line < first),
                found.partition_point(|hit| hit.start_line <= last),
            )
        }
        Window::Cols(before, after) => {
            let first = primary.start.saturating_sub(before);
            let last = primary.end.saturating_add(after).min(len);
            (
                found.partition_point(|hit| hit.start < first),
                found.partition_point(|hit| hit.start < last),
            )
        }
    };
    start..end.max(start)
}
