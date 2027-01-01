use anyhow::Result;
use regex_syntax::hir::{Class, Hir, HirKind};

use crate::keywords::weight;
use crate::literals::Literals;

const LIMIT: u64 = 1 << 20;
const MAX_PATHS: usize = 24;
const MAX_PREFIX: u64 = 400;
const MAX_WORDS: usize = 96;
const MAX_COST: u64 = 400_000;
pub const LITERAL: usize = 4;

const LONG_S: u32 = 0x17f;
const KELVIN: u32 = 0x212a;
const UPPER: u128 = ((1 << 26) - 1) << b'A';

#[derive(Debug)]
struct Set {
    letters: u128,
    widest: u32,
    bytes: u8,
    breaks: bool,
}

impl Set {
    fn new(ranges: impl IntoIterator<Item = (u32, u32)>) -> Self {
        let mut set = Self {
            letters: 0,
            widest: 0,
            bytes: 1,
            breaks: false,
        };
        for (start, end) in ranges {
            set.bytes = encoded_len(end);
            set.breaks |= start <= 10 && 10 <= end;
            if end < 0x80 {
                set.widest = set.widest.max(end - start);
                set.letters |= u128::MAX << start & u128::MAX >> (127 - end);
            } else if start != end || !matches!(end, LONG_S | KELVIN) {
                set.widest = u32::MAX;
            }
        }
        let upper = set.letters & UPPER;
        set.letters = set.letters ^ upper | upper << (b'a' - b'A');
        set
    }

    const fn count(&self) -> usize {
        self.letters.count_ones() as usize
    }

    fn letters(&self) -> impl Iterator<Item = u8> {
        let mut left = self.letters;
        std::iter::from_fn(move || {
            let letter = left.trailing_zeros() as u8;
            left &= left.checked_sub(1)?;
            Some(letter)
        })
    }
}

#[derive(Debug)]
enum Node {
    Set(Set),
    Repeat(Box<Self>, u32, Option<u32>),
    Concat(Vec<Self>),
    Alt(Vec<Self>),
}

fn convert(hir: &Hir) -> Node {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => Node::Concat(Vec::new()),
        HirKind::Literal(literal) => Node::Concat(
            String::from_utf8_lossy(&literal.0)
                .chars()
                .map(|c| Node::Set(Set::new([(c as u32, c as u32)])))
                .collect(),
        ),
        HirKind::Class(Class::Unicode(set)) => Node::Set(Set::new(
            set.ranges()
                .iter()
                .map(|range| (range.start() as u32, range.end() as u32)),
        )),
        HirKind::Class(Class::Bytes(set)) => Node::Set(Set::new(
            set.ranges()
                .iter()
                .map(|range| (u32::from(range.start()), u32::from(range.end()))),
        )),
        HirKind::Repetition(found) => {
            Node::Repeat(Box::new(convert(&found.sub)), found.min, found.max)
        }
        HirKind::Capture(found) => convert(&found.sub),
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

const fn encoded_len(c: u32) -> u8 {
    match c {
        0..0x80 => 1,
        0x80..0x800 => 2,
        0x800..0x10000 => 3,
        _ => 4,
    }
}

fn extent(node: &Node) -> Extent {
    match node {
        Node::Set(set) => Extent {
            bytes: Some(u64::from(set.bytes)),
            lines: Some(u64::from(set.breaks)),
        },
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Back {
    pub word: usize,
    pub back: usize,
}

#[derive(Clone, Copy)]
struct Prefix {
    last: usize,
    len: usize,
    extent: Extent,
}

struct Letter {
    letter: u8,
    before: Prefix,
}

struct Lead<'a> {
    words: &'a [String],
    letters: Vec<Letter>,
    done: Vec<Back>,
    deepest: Extent,
}

impl Lead<'_> {
    fn step(&mut self, node: &Node, input: Vec<Prefix>) -> Option<Vec<Prefix>> {
        if input.is_empty() {
            return Some(input);
        }
        match node {
            Node::Set(set) => {
                if set.widest > 16 || set.count() > 16 || set.count() * input.len() > 512 {
                    return None;
                }
                let mut out = Vec::with_capacity(set.count() * input.len());
                let extent = extent(node);
                for prefix in input {
                    out.extend(
                        set.letters()
                            .filter_map(|letter| self.longer(prefix, letter, extent)),
                    );
                }
                Some(out)
            }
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
                    out.extend_from_slice(&current);
                }
                for count in 1..=optional.unwrap_or(*min) {
                    if current.is_empty() {
                        break;
                    }
                    current = self.step(sub, current)?;
                    if optional.is_some() && count >= *min {
                        out.extend_from_slice(&current);
                    }
                }
                if optional.is_none() && !current.is_empty() {
                    return None;
                }
                Some(out)
            }
        }
    }

    fn longer(&mut self, before: Prefix, letter: u8, extent: Extent) -> Option<Prefix> {
        let longer = Prefix {
            last: self.letters.len(),
            len: before.len + 1,
            extent: before.extent.then(extent),
        };
        self.letters.push(Letter { letter, before });
        let mut any = false;
        for (word, keyword) in self.words.iter().enumerate() {
            if let Some(before) = self.without(longer, keyword.as_bytes()) {
                any = true;
                self.deepest = self.deepest.or(before.extent);
                let back = before.len;
                let found = Back { word, back };
                if !self.done.contains(&found) {
                    self.done.push(found);
                }
            }
        }
        (!any).then_some(longer)
    }

    fn without(&self, prefix: Prefix, word: &[u8]) -> Option<Prefix> {
        word.iter().rev().try_fold(prefix, |prefix, wanted| {
            let last = self.letters.get(prefix.last)?;
            (prefix.len > 0 && last.letter == *wanted).then_some(last.before)
        })
    }
}

fn lead(nodes: &[Node], words: &[String]) -> Option<(Vec<Back>, Extent)> {
    let mut lead = Lead {
        words,
        letters: Vec::new(),
        done: Vec::new(),
        deepest: ZERO,
    };
    let mut current = vec![Prefix {
        last: 0,
        len: 0,
        extent: ZERO,
    }];
    for node in nodes {
        current = lead.step(node, current)?;
        if current.is_empty() {
            return Some((lead.done, lead.deepest));
        }
    }
    None
}

fn window(node: &Node, words: &[String]) -> Option<(Extent, Extent)> {
    match node {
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
                if let Some((_, deepest)) = lead(&subs[i..], words) {
                    let start = before.then(deepest);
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
        Node::Set(_) => {
            let (_, deepest) = lead(std::slice::from_ref(node), words)?;
            Some((deepest, extent(node)))
        }
    }
}

fn flatten<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    match node {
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
        Node::Set(set) => (set.bytes == 1).then_some(1),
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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Word {
    letters: [u8; LITERAL],
    len: usize,
}

impl Word {
    const EMPTY: Self = Self {
        letters: [0; LITERAL],
        len: 0,
    };

    fn bytes(&self) -> &[u8] {
        &self.letters[..self.len]
    }

    const fn is_whole(self) -> bool {
        self.len == LITERAL
    }

    const fn longer(mut self, letter: u8) -> Self {
        self.letters[self.len] = letter;
        self.len += 1;
        self
    }
}

fn grow(node: &Node, input: Vec<Word>) -> (Vec<Word>, bool) {
    if input.iter().all(|word| word.is_whole()) {
        return (input, true);
    }
    match node {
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
            let mut out: Vec<Word> = Vec::new();
            let mut whole = true;
            for sub in subs {
                let (next, all) = grow(sub, input.clone());
                whole &= all;
                add_new(&mut out, &next);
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
            add_new(&mut out, &input);
            if !whole || out.len() > MAX_WORDS / 2 {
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
        Node::Set(set) => {
            if set.widest > 10 || set.count() * input.len() > MAX_WORDS / 2 {
                return (input, false);
            }
            let mut out = Vec::with_capacity(set.count() * input.len());
            for word in input {
                if word.is_whole() {
                    out.push(word);
                } else {
                    out.extend(set.letters().map(|letter| word.longer(letter)));
                }
            }
            (out, true)
        }
    }
}

fn add_new(words: &mut Vec<Word>, more: &[Word]) {
    for word in more {
        if !words.contains(word) {
            words.push(*word);
        }
    }
}

fn rare_first(node: &Node) -> Option<[u8; 4]> {
    let Node::Set(set) = node else {
        return None;
    };
    let common = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'"' | b'.');
    if set.bytes > 1 || set.widest > 3 || set.count() > 4 || set.letters().any(common) {
        return None;
    }
    let mut out = [set.letters().next()?; 4];
    for (place, letter) in out.iter_mut().zip(set.letters()) {
        *place = letter;
    }
    Some(out)
}

fn cost(words: &[Word]) -> Option<u64> {
    words
        .iter()
        .map(|word| {
            (word.len >= 2).then(|| {
                word.bytes()
                    .iter()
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

fn anchor(path: &[&Node]) -> Option<(Vec<Word>, Origin)> {
    let first = path.first().and_then(|node| rare_first(node));
    let mut before = Some(0);
    let mut exact = true;
    let mut best: Option<(u64, Vec<Word>, Origin)> = None;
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
            let mut words = vec![Word::EMPTY];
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
    literals: Literals,
    origins: Vec<Vec<Origin>>,
    pub reach: usize,
}

pub struct Chunk<'a> {
    pub text: &'a [u8],
    pub at: usize,
    pub lowered: &'a [u8],
}

impl Anchors {
    pub fn starts(&self, chunk: &Chunk<'_>, starts: &mut Vec<usize>) {
        let Chunk { text, at, lowered } = chunk;
        self.literals.each(lowered, |id, found| {
            let found = at + found;
            for origin in &self.origins[id] {
                match origin {
                    Origin::Exactly(back) => starts.extend(found.checked_sub(*back)),
                    Origin::Within(back, first) => starts.extend(
                        (found.saturating_sub(*back)..found)
                            .filter(|start| first.contains(&text[*start])),
                    ),
                }
            }
        });
    }
}

fn anchors(node: &Node) -> Result<Option<Anchors>> {
    let mut nodes = Vec::new();
    flatten(node, &mut nodes);
    let mut all = Vec::new();
    paths(nodes, &mut all);
    if all.len() > MAX_PATHS {
        return Ok(None);
    }
    let mut found: Vec<(Word, Origin)> = Vec::new();
    for path in &all {
        let Some((words, origin)) = anchor(path) else {
            return Ok(None);
        };
        found.extend(words.into_iter().map(|word| (word, origin)));
    }
    if found.is_empty() || found.len() > MAX_WORDS {
        return Ok(None);
    }
    found.sort_by_key(|(word, _)| *word);
    let mut words: Vec<(&[u8], usize)> = Vec::new();
    let mut origins: Vec<Vec<Origin>> = Vec::new();
    for (word, origin) in &found {
        let word = word.bytes();
        match (words.last(), origins.last_mut()) {
            (Some((shorter, _)), Some(known)) if word.starts_with(shorter) => {
                if !known.contains(origin) {
                    known.push(*origin);
                }
            }
            _ => {
                words.push((word, origins.len()));
                origins.push(vec![*origin]);
            }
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
        if usable && let Some((starts, _)) = lead(std::slice::from_ref(&node), keywords) {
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
    use super::{Back, Extent, Origin, Plan, Set};
    use fastrand::Rng;
    use h56m_pattern::read;

    fn plan(pattern: &str, keywords: &[&str]) -> Plan {
        let keywords: Vec<String> = keywords.iter().map(|word| (*word).to_owned()).collect();
        Plan::new(&read(pattern).unwrap(), &keywords).unwrap()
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
    fn a_class_holds_the_lower_case_letters_of_its_range() {
        let mut random = Rng::with_seed(2);
        for _ in 0..2_000 {
            let start = random.usize(..0x80) as u8;
            let end = start + random.usize(..0x80 - usize::from(start)) as u8;
            let set = Set::new([(u32::from(start), u32::from(end))]);
            let mut letters = (start..=end)
                .map(|letter| letter.to_ascii_lowercase())
                .collect::<Vec<_>>();
            letters.sort_unstable();
            letters.dedup();
            assert_eq!(set.letters().collect::<Vec<_>>(), letters);
            assert_eq!(set.widest, u32::from(end - start));
            assert_eq!(set.breaks, (start..=end).contains(&b'\n'));
        }
    }

    #[test]
    fn a_keyword_in_any_case_keeps_its_place_beside_the_kelvin_sign_and_the_long_s() {
        let Plan::Starts(starts) = plan("(?i)[xy]key_s([a-z]{4})", &["key_s"]) else {
            panic!("the keyword has a fixed place");
        };
        assert_eq!(starts, [Back { word: 0, back: 1 }]);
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
