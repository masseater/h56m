use std::collections::HashMap;

use anyhow::Result;
use regex_syntax::hir::{Class, Hir, HirKind};

use super::keywords::weight;
use super::literals::Literals;

const LIMIT: u64 = 1 << 20;
const MAX_PATHS: usize = 24;
const MAX_PREFIX: u64 = 400;
const MAX_WORDS: usize = 96;
const MAX_COST: u64 = 400_000;
const LITERAL: usize = 4;

type Ranges = Vec<(u32, u32)>;

#[derive(Debug)]
enum Node {
    Empty,
    Set(Ranges),
    Capture(Box<Self>),
    Repeat(Box<Self>, u32, Option<u32>),
    Concat(Vec<Self>),
    Alt(Vec<Self>),
}

fn convert(hir: &Hir) -> Node {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => Node::Empty,
        HirKind::Literal(literal) => Node::Concat(
            String::from_utf8_lossy(&literal.0)
                .chars()
                .map(|c| Node::Set(vec![(c as u32, c as u32)]))
                .collect(),
        ),
        HirKind::Class(Class::Unicode(set)) => Node::Set(
            set.ranges()
                .iter()
                .map(|range| (range.start() as u32, range.end() as u32))
                .collect(),
        ),
        HirKind::Class(Class::Bytes(set)) => Node::Set(
            set.ranges()
                .iter()
                .map(|range| (u32::from(range.start()), u32::from(range.end())))
                .collect(),
        ),
        HirKind::Repetition(found) => {
            Node::Repeat(Box::new(convert(&found.sub)), found.min, found.max)
        }
        HirKind::Capture(found) => Node::Capture(Box::new(convert(&found.sub))),
        HirKind::Concat(subs) => Node::Concat(subs.iter().map(convert).collect()),
        HirKind::Alternation(subs) => Node::Alt(subs.iter().map(convert).collect()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extent {
    pub bytes: Option<u64>,
    pub lines: Option<u64>,
}

const ZERO: Extent = Extent {
    bytes: Some(0),
    lines: Some(0),
};

fn add(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    Some(a? + b?).filter(|sum| *sum <= LIMIT)
}

fn times(a: Option<u64>, count: Option<u32>) -> Option<u64> {
    if a == Some(0) {
        return a;
    }
    a?.checked_mul(u64::from(count?))
        .filter(|product| *product <= LIMIT)
}

fn widest(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    Some(a?.max(b?))
}

impl Extent {
    fn then(self, other: Self) -> Self {
        Self {
            bytes: add(self.bytes, other.bytes),
            lines: add(self.lines, other.lines),
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            bytes: widest(self.bytes, other.bytes),
            lines: widest(self.lines, other.lines),
        }
    }

    const fn bounded(self) -> bool {
        self.bytes.is_some() || self.lines.is_some()
    }
}

const fn encoded_len(c: u32) -> u64 {
    match c {
        0..0x80 => 1,
        0x80..0x800 => 2,
        0x800..0x10000 => 3,
        _ => 4,
    }
}

fn extent(node: &Node) -> Extent {
    match node {
        Node::Empty => ZERO,
        Node::Set(ranges) => Extent {
            bytes: Some(ranges.last().map_or(1, |(_, end)| encoded_len(*end))),
            lines: Some(u64::from(
                ranges.iter().any(|(start, end)| *start <= 10 && 10 <= *end),
            )),
        },
        Node::Capture(sub) => extent(sub),
        Node::Repeat(sub, _, max) => {
            let sub = extent(sub);
            Extent {
                bytes: times(sub.bytes, *max),
                lines: times(sub.lines, *max),
            }
        }
        Node::Concat(subs) => extent_of(subs),
        Node::Alt(subs) => subs.iter().map(extent).fold(ZERO, Extent::or),
    }
}

fn extent_of(nodes: &[Node]) -> Extent {
    nodes.iter().map(extent).fold(ZERO, Extent::then)
}

fn letters(ranges: &Ranges, span: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for (start, end) in ranges {
        if start == end && matches!(start, 0x17f | 0x212a) {
            continue;
        }
        if *end >= 0x80 || end - start > span {
            return None;
        }
        for c in *start..=*end {
            let c = (c as u8).to_ascii_lowercase();
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Back {
    pub word: usize,
    pub back: usize,
}

struct Lead<'a> {
    words: &'a [String],
    done: Vec<Back>,
}

impl Lead<'_> {
    fn step(&mut self, node: &Node, input: Vec<Vec<u8>>) -> Option<Vec<Vec<u8>>> {
        if input.is_empty() {
            return Some(input);
        }
        match node {
            Node::Empty => Some(input),
            Node::Set(ranges) => {
                let letters = letters(ranges, 16)?;
                if letters.len() > 16 || letters.len() * input.len() > 512 {
                    return None;
                }
                let mut out = Vec::new();
                for prefix in &input {
                    for letter in &letters {
                        let mut text = prefix.clone();
                        text.push(*letter);
                        if !self.finish(&text) {
                            out.push(text);
                        }
                    }
                }
                Some(out)
            }
            Node::Capture(sub) => self.step(sub, input),
            Node::Concat(subs) => subs
                .iter()
                .try_fold(input, |input, sub| self.step(sub, input)),
            Node::Alt(subs) => {
                let mut out = Vec::new();
                for sub in subs {
                    out.extend(self.step(sub, input.clone())?);
                }
                (out.len() <= 512).then_some(out)
            }
            Node::Repeat(sub, min, max) => {
                let optional = max.filter(|max| *max <= 4);
                let mut out = Vec::new();
                let mut current = input;
                if optional.is_none() && *min == 0 {
                    return None;
                }
                if *min == 0 {
                    out.extend(current.iter().cloned());
                }
                for count in 1..=optional.unwrap_or(*min) {
                    if current.is_empty() {
                        break;
                    }
                    current = self.step(sub, current)?;
                    if optional.is_some() && count >= *min {
                        out.extend(current.iter().cloned());
                    }
                }
                if optional.is_none() && !current.is_empty() {
                    return None;
                }
                Some(out)
            }
        }
    }

    fn finish(&mut self, text: &[u8]) -> bool {
        let mut any = false;
        for (word, keyword) in self.words.iter().enumerate() {
            if text.ends_with(keyword.as_bytes()) {
                any = true;
                let found = Back {
                    word,
                    back: text.len() - keyword.len(),
                };
                if !self.done.contains(&found) {
                    self.done.push(found);
                }
            }
        }
        any
    }
}

fn lead(nodes: &[Node], words: &[String]) -> Option<Vec<Back>> {
    let mut lead = Lead {
        words,
        done: Vec::new(),
    };
    let mut current = vec![Vec::new()];
    for node in nodes {
        current = lead.step(node, current)?;
        if current.is_empty() {
            return Some(lead.done);
        }
    }
    None
}

fn window(node: &Node, words: &[String]) -> Option<(Extent, Extent)> {
    match node {
        Node::Capture(sub) => window(sub, words),
        Node::Alt(subs) => {
            let mut all = (ZERO, ZERO);
            for sub in subs {
                let (before, after) = window(sub, words)?;
                all = (all.0.or(before), all.1.or(after));
            }
            (all.0.bounded() && all.1.bounded()).then_some(all)
        }
        Node::Repeat(sub, min, _) => {
            if *min == 0 {
                return None;
            }
            let (before, after) = window(sub, words)?;
            let after = after.then(extent(node));
            after.bounded().then_some((before, after))
        }
        Node::Concat(subs) => {
            let mut before = ZERO;
            for (i, sub) in subs.iter().enumerate() {
                if let Some(done) = lead(&subs[i..], words) {
                    let deep = done.iter().map(|found| found.back as u64).max();
                    let start = before.then(Extent {
                        bytes: deep.or(Some(0)),
                        lines: Some(0),
                    });
                    let after = extent_of(&subs[i..]);
                    if start.bounded() && after.bounded() {
                        return Some((start, after));
                    }
                }
                if let Some((inner, rest)) = window(sub, words) {
                    let start = before.then(inner);
                    let after = rest.then(extent_of(&subs[i + 1..]));
                    if start.bounded() && after.bounded() {
                        return Some((start, after));
                    }
                }
                before = before.then(extent(sub));
                if !before.bounded() {
                    return None;
                }
            }
            None
        }
        Node::Empty | Node::Set(_) => {
            let done = lead(std::slice::from_ref(node), words)?;
            let deep = done.iter().map(|found| found.back as u64).max();
            Some((
                Extent {
                    bytes: deep.or(Some(0)),
                    lines: Some(0),
                },
                extent(node),
            ))
        }
    }
}

fn flatten<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    match node {
        Node::Empty => {}
        Node::Capture(sub) => flatten(sub, out),
        Node::Concat(subs) => {
            for sub in subs {
                flatten(sub, out);
            }
        }
        _ => out.push(node),
    }
}

fn paths<'a>(nodes: Vec<&'a Node>, out: &mut Vec<Vec<&'a Node>>) {
    if out.len() > MAX_PATHS {
        return;
    }
    let Some(Node::Alt(subs)) = nodes.first() else {
        out.push(nodes);
        return;
    };
    for sub in subs {
        let mut next = Vec::new();
        flatten(sub, &mut next);
        next.extend_from_slice(&nodes[1..]);
        paths(next, out);
    }
}

fn is_fixed(node: &Node) -> bool {
    fixed_len(node).is_some()
}

fn fixed_len(node: &Node) -> Option<u64> {
    match node {
        Node::Empty => Some(0),
        Node::Set(ranges) => ranges.iter().all(|(_, end)| *end < 0x80).then_some(1),
        Node::Capture(sub) => fixed_len(sub),
        Node::Repeat(sub, min, max) => (Some(*min) == *max)
            .then(|| fixed_len(sub))
            .flatten()
            .map(|len| len * u64::from(*min)),
        Node::Concat(subs) => subs.iter().map(fixed_len).sum(),
        Node::Alt(subs) => {
            let first = fixed_len(subs.first()?)?;
            subs.iter()
                .all(|sub| fixed_len(sub) == Some(first))
                .then_some(first)
        }
    }
}

fn grow(node: &Node, input: Vec<Vec<u8>>) -> (Vec<Vec<u8>>, bool) {
    if input.iter().all(|text| text.len() >= LITERAL) {
        return (input, true);
    }
    match node {
        Node::Empty => (input, true),
        Node::Capture(sub) => grow(sub, input),
        Node::Concat(subs) => {
            let mut current = input;
            for sub in subs {
                let (next, whole) = grow(sub, current);
                current = next;
                if !whole {
                    return (current, false);
                }
            }
            (current, true)
        }
        Node::Alt(subs) => {
            let mut out: Vec<Vec<u8>> = Vec::new();
            let mut whole = true;
            for sub in subs {
                let (next, all) = grow(sub, input.clone());
                whole &= all;
                for text in next {
                    if !out.contains(&text) {
                        out.push(text);
                    }
                }
            }
            if out.len() > MAX_WORDS / 2 {
                (input, false)
            } else {
                (out, whole)
            }
        }
        Node::Repeat(sub, 0, max) => {
            if *max != Some(1) {
                return (input, false);
            }
            let (mut out, whole) = grow(sub, input.clone());
            if !whole {
                return (input, false);
            }
            for text in &input {
                if !out.contains(text) {
                    out.push(text.clone());
                }
            }
            if out.len() > MAX_WORDS / 2 {
                (input, false)
            } else {
                (out, true)
            }
        }
        Node::Repeat(sub, min, max) => {
            let (next, whole) = grow(sub, input);
            if whole && *min > 1 {
                (grow(sub, next).0, false)
            } else {
                (next, whole && *max == Some(1))
            }
        }
        Node::Set(ranges) => {
            let Some(letters) = letters(ranges, 10) else {
                return (input, false);
            };
            if letters.len() * input.len() > MAX_WORDS / 2 {
                return (input, false);
            }
            let mut out = Vec::new();
            for text in input {
                if text.len() >= LITERAL {
                    out.push(text);
                    continue;
                }
                for letter in &letters {
                    let mut text = text.clone();
                    text.push(*letter);
                    out.push(text);
                }
            }
            (out, true)
        }
    }
}

fn rare_first(node: &Node) -> Option<[u8; 4]> {
    let Node::Set(ranges) = node else {
        return None;
    };
    let mut bytes = Vec::new();
    for (start, end) in ranges {
        if *end >= 0x80 || end - start > 3 {
            return None;
        }
        bytes.extend((*start..=*end).map(|c| c as u8));
    }
    let common = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'"' | b'.');
    if bytes.is_empty() || bytes.len() > 4 || bytes.iter().any(common) {
        return None;
    }
    let mut out = [bytes[0]; 4];
    out[..bytes.len()].copy_from_slice(&bytes);
    Some(out)
}

fn cost(words: &[Vec<u8>]) -> Option<u64> {
    words
        .iter()
        .map(|word| {
            (word.len() >= 2).then(|| {
                word.iter()
                    .fold(1 << 24, |cost, byte| cost * weight(*byte) / 400)
                    + 1
            })
        })
        .sum()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Exactly(usize),
    Within(usize, [u8; 4]),
}

fn anchor(path: &[&Node]) -> Option<(Vec<Vec<u8>>, Origin)> {
    let first = path.first().and_then(|node| rare_first(node));
    let mut before = Some(0);
    let mut exact = true;
    let mut best: Option<(u64, Vec<Vec<u8>>, Origin)> = None;
    for i in 0..path.len() {
        let Some(back) = before.filter(|back| *back <= MAX_PREFIX) else {
            break;
        };
        let origin = if exact {
            Some(Origin::Exactly(back as usize))
        } else {
            first.map(|first| Origin::Within(back as usize, first))
        };
        if let Some(origin) = origin {
            let mut words = vec![Vec::new()];
            for node in &path[i..] {
                let (next, whole) = grow(node, words);
                words = next;
                if !whole {
                    break;
                }
            }
            if let Some(cost) = cost(&words)
                && best.as_ref().is_none_or(|(least, ..)| cost < *least)
            {
                best = Some((cost, words, origin));
            }
        }
        before = add(before, extent(path[i]).bytes);
        exact &= is_fixed(path[i]);
    }
    best.filter(|(cost, ..)| *cost <= MAX_COST)
        .map(|(_, words, origin)| (words, origin))
}

pub struct Anchors {
    pub literals: Literals,
    pub origins: Vec<Vec<Origin>>,
    pub reach: usize,
}

fn anchors(node: &Node) -> Result<Option<Anchors>> {
    let mut nodes = Vec::new();
    flatten(node, &mut nodes);
    let mut all = Vec::new();
    paths(nodes, &mut all);
    if all.len() > MAX_PATHS {
        return Ok(None);
    }
    let mut found: Vec<(Vec<u8>, Origin)> = Vec::new();
    for path in &all {
        let Some((words, origin)) = anchor(path) else {
            return Ok(None);
        };
        found.extend(words.into_iter().map(|word| (word, origin)));
    }
    if found.is_empty() || found.len() > MAX_WORDS {
        return Ok(None);
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let mut words: Vec<(String, usize)> = Vec::new();
    let mut origins: Vec<Vec<Origin>> = Vec::new();
    let mut ids = HashMap::new();
    for (word, _) in &found {
        let word = String::from_utf8_lossy(word).into_owned();
        if words
            .last()
            .is_none_or(|(shorter, _)| !word.starts_with(shorter.as_str()))
        {
            ids.insert(word.clone(), words.len());
            words.push((word, origins.len()));
            origins.push(Vec::new());
        }
    }
    for (word, origin) in &found {
        let word = String::from_utf8_lossy(word);
        let id = (1..=word.len()).find_map(|len| ids.get(&word[..len]));
        if let Some(id) = id
            && !origins[*id].contains(origin)
        {
            origins[*id].push(*origin);
        }
    }
    let reach = origins
        .iter()
        .flatten()
        .map(|origin| match origin {
            Origin::Exactly(back) | Origin::Within(back, _) => *back,
        })
        .max()
        .unwrap_or(0);
    Ok(Some(Anchors {
        literals: Literals::new(&words)?,
        origins,
        reach,
    }))
}

pub enum Plan {
    Starts(Vec<Back>),
    Anchors(Anchors),
    Window(Extent, Extent),
    Whole,
}

impl Plan {
    pub fn new(hir: &Hir, keywords: &[String]) -> Result<Self> {
        let node = convert(hir);
        let usable = !keywords.is_empty() && keywords.iter().all(|word| !word.is_empty());
        if usable && let Some(starts) = lead(std::slice::from_ref(&node), keywords) {
            return Ok(Self::Starts(starts));
        }
        if let Some(anchors) = anchors(&node)? {
            return Ok(Self::Anchors(anchors));
        }
        if usable && let Some((before, after)) = window(&node, keywords) {
            return Ok(Self::Window(before, after));
        }
        Ok(Self::Whole)
    }
}

#[cfg(test)]
mod tests {
    use super::{Back, Extent, Origin, Plan};
    use crate::detector::syntax;

    fn plan(pattern: &str, keywords: &[&str]) -> Plan {
        let keywords: Vec<String> = keywords.iter().map(|word| (*word).to_owned()).collect();
        Plan::new(&syntax::parse(pattern).unwrap(), &keywords).unwrap()
    }

    fn origins(pattern: &str, keywords: &[&str]) -> Vec<Origin> {
        match plan(pattern, keywords) {
            Plan::Anchors(anchors) => {
                let mut origins = anchors.origins.concat();
                origins.dedup();
                origins
            }
            _ => panic!("{pattern} has no literal of its own"),
        }
    }

    #[test]
    fn a_keyword_that_begins_the_match_gives_its_start() {
        let Plan::Starts(starts) = plan("[xy]key([a-z]{4})", &["key"]) else {
            panic!("the keyword has a fixed place");
        };
        assert_eq!(starts, [Back { word: 0, back: 1 }]);
    }

    #[test]
    fn a_literal_after_a_fixed_prefix_gives_the_exact_start() {
        assert_eq!(
            origins("[a-z0-9]{32}-us[0-9]{1,2}", &["mailchimp"]),
            [Origin::Exactly(32)]
        );
    }

    #[test]
    fn a_literal_after_a_loose_prefix_looks_back_for_rare_punctuation() {
        let found = origins("<[a-z ]{0,9}zqxj([0-9]+)", &["apikey"]);
        assert_eq!(found, [Origin::Within(10, [b'<'; 4])]);
    }

    #[test]
    fn a_keyword_in_the_middle_gives_a_window() {
        let Plan::Window(before, after) = plan("[a-z.]{0,9}key[a-z ]{0,5}[0-9]{4}", &["key"])
        else {
            panic!("the keyword is always in the match");
        };
        let bytes = |bytes| Extent {
            bytes: Some(bytes),
            lines: Some(0),
        };
        assert_eq!((before, after), (bytes(9), bytes(12)));
    }

    #[test]
    fn a_match_without_its_keyword_needs_the_whole_text() {
        assert!(matches!(plan("[a-z]+=[0-9]{4}", &["key"]), Plan::Whole));
    }
}
