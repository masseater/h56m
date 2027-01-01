use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use h56m_filter::{Confidence, Facts, Value};
use h56m_pattern::Groups;
use h56m_search::{Matches, Place as _, Text};
use h56m_text::{Lines, Range, line_end, line_start};

use super::codec::{self, Segment};
use super::facts::{Found, FoundPath, Graded};
use super::hits::{Hit, Near, attached};
use super::owners::Owners;
use super::rules::{Rule, Rules, Window};

pub struct Place<'a> {
    rules: &'a Rules,
    path: &'a str,
    written: Value,
    skipped: Vec<bool>,
}

impl<'a> Place<'a> {
    pub fn new(rules: &'a Rules, path: &'a str) -> Self {
        let written = Value::text(path);
        let answers = rules.filters.prefiltered(&written);
        let skipped = answers.map(|answer| {
            answer.unwrap_or_else(|error| {
                tracing::warn!(path, %error, "prefilter evaluation failed");
                false
            })
        });
        Self {
            rules,
            path,
            skipped: skipped.collect(),
            written,
        }
    }
}

impl h56m_search::Place for Place<'_> {
    fn skips(&self, rule: usize) -> bool {
        let prefilter = self.rules.all[rule].prefilter;
        prefilter.is_some_and(|index| self.skipped[index])
    }

    fn covers(&self, rule: usize) -> Result<bool> {
        self.rules.all[rule].covers_path(self.path)
    }
}

struct Level<'a> {
    text: &'a Text<'a>,
    decodings: &'a [Vec<Segment>],
    fragment: OnceCell<Value>,
}

impl Level<'_> {
    fn decoded_near(&self, range: Range) -> Option<Range> {
        codec::overlapping(self.decodings.last()?, range)
    }
}

pub struct Judge<'a> {
    rules: &'a Rules,
    place: &'a Place<'a>,
    raw: &'a [u8],
    lines: OnceCell<Lines<'a>>,
    hits: Vec<Hit>,
    owners: Owners,
}

impl<'a> Judge<'a> {
    pub fn new(place: &'a Place<'a>, raw: &'a [u8]) -> Self {
        Self {
            rules: place.rules,
            place,
            raw,
            lines: OnceCell::new(),
            hits: Vec::new(),
            owners: Owners::default(),
        }
    }

    fn lines(&self) -> &Lines<'a> {
        self.lines.get_or_init(|| Lines::new(self.raw))
    }

    pub fn judge(
        &mut self,
        text: &Text<'_>,
        decodings: &[Vec<Segment>],
        matches: Vec<Matches>,
    ) -> Result<()> {
        let level = Level {
            text,
            decodings,
            fragment: OnceCell::new(),
        };
        let earlier = self.hits.len();
        for Matches { rule: id, ranges } in matches {
            let rule = &self.rules.all[id];
            if rule.reads_text() {
                let hits = self.primary(id, rule, &level, ranges)?;
                self.keep(id, rule, hits, earlier);
            } else if decodings.is_empty() {
                let hit = self.named(id, rule)?;
                self.hits.extend(hit);
            }
        }
        Ok(())
    }

    fn keep(&mut self, id: usize, rule: &Rule, mut hits: Vec<Hit>, earlier: usize) {
        claim(&mut self.owners, self.rules, &hits);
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
                    self.hits[*at].components.append(&mut hit.components);
                }
                same.is_none()
            });
        }
        self.hits.append(&mut hits);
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
            let is_beaten = rule.reads_text() && owners.beat(rule.config.specificity, hit);
            !is_beaten && !hidden.contains(&place)
        };
        let reported: Vec<bool> = hits.iter().map(is_reported).collect();
        let hits = hits.into_iter().zip(reported);
        hits.filter_map(|(hit, is_reported)| is_reported.then_some(hit))
            .collect()
    }

    fn filtered(&self, rule: &Rule, facts: &dyn Facts) -> (bool, Option<Confidence>) {
        let mut confidence = None;
        for index in [self.rules.filter, rule.filter].into_iter().flatten() {
            let finding = Graded { facts, confidence };
            let answer = self
                .rules
                .filters
                .answer(index, &finding, &self.place.written);
            let skip = answer.skips.unwrap_or_else(|error| {
                tracing::warn!(rule = %rule.config.id, %error, "filter evaluation failed");
                false
            });
            confidence = answer.confidence.or(confidence);
            if skip {
                return (true, confidence);
            }
        }
        (false, confidence)
    }

    fn named(&self, id: usize, rule: &Rule) -> Result<Option<Hit>> {
        if self.place.path.is_empty() || !self.place.covers(id)? {
            return Ok(None);
        }
        let facts = FoundPath {
            path: self.place.path,
            config: &rule.config,
        };
        let (skip, confidence) = self.filtered(rule, &facts);
        Ok((!skip).then(|| Hit {
            confidence,
            ..Hit::found(id, Arc::default(), 0, 0)
        }))
    }

    fn primary(
        &self,
        id: usize,
        rule: &Rule,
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
            self.hit(id, rule, level, range, is_beaten).transpose()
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
        level: &Level<'_>,
        whole: Range,
        is_beaten: impl Fn(&Hit) -> bool,
    ) -> Result<Option<Hit>> {
        let (raw, current) = (self.raw, level.text.bytes());
        let near = level.decoded_near(whole);
        let inner = without_breaks(current, whole);
        let matched = if near.is_some() { whole } else { inner };
        let (original, encoded) = codec::to_original(level.decodings, matched);
        let (start, end) = (original.start.min(raw.len()), original.end.min(raw.len()));
        let matcher = self.rules.search.matcher(id)?;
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
        let (skip, confidence) = self.filtered(rule, &facts);
        if skip {
            return Ok(None);
        }
        hit.confidence = confidence;
        hit.start_line = self.lines().number(start);
        hit.end_line = self.lines().number(end.max(start));
        Ok(Some(hit))
    }

    fn has_decoded_component(&self, rule: &Rule, level: &Level<'_>) -> Result<bool> {
        for component in &rule.components {
            let id = component.rule;
            if self.rules.all[id].reads_text()
                && !self.place.skips(id)
                && self.place.covers(id)?
                && self
                    .rules
                    .search
                    .matches_of(id, level.text)?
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
        if self.place.skips(id) {
            return Ok(Rc::default());
        }
        if !rule.reads_text() {
            return Ok(self.named(id, rule)?.into_iter().collect());
        }
        if !self.place.covers(id)? {
            return Ok(Rc::default());
        }
        let hits = self
            .rules
            .search
            .matches_of(id, level.text)?
            .into_iter()
            .filter_map(|range| self.hit(id, rule, level, range, |_| false).transpose());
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
        if rule.reads_text() && rule.config.specificity > rules.least_specific {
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
    let count = groups.count();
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
