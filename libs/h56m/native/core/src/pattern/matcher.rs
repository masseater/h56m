use std::cell::RefCell;
use std::sync::OnceLock;

use anyhow::{Result, anyhow};
use regex_automata::hybrid::dfa::{Cache, Config, DFA, OverlappingState};
use regex_automata::nfa::thompson::{self, State, WhichCaptures};
use regex_automata::util::look::LookMatcher;
use regex_automata::util::pool::Pool;
use regex_automata::util::primitives::StateID;
use regex_automata::{Anchored, Input, MatchKind, PatternID};
use regex_syntax::hir::Hir;

use super::{go, syntax};

const NFA_LIMIT: usize = 1 << 28;
const CACHE: usize = 1 << 26;
const NONE: usize = usize::MAX;
const KEY_BITS: u32 = 44;

thread_local! {
    static COMPILER: RefCell<thompson::Compiler> = RefCell::new(thompson::Compiler::new());
}

fn automaton(hir: &Hir, reverse: bool) -> Result<DFA> {
    let nfa = COMPILER.with_borrow_mut(|compiler| {
        compiler
            .configure(
                thompson::Config::new()
                    .reverse(reverse)
                    .nfa_size_limit(Some(NFA_LIMIT))
                    .which_captures(if reverse {
                        WhichCaptures::None
                    } else {
                        WhichCaptures::All
                    }),
            )
            .build_from_hir(hir)
            .map_err(|error| anyhow!("{error}"))
    })?;
    DFA::builder()
        .configure(
            Config::new()
                .match_kind(if reverse {
                    MatchKind::All
                } else {
                    MatchKind::LeftmostFirst
                })
                .cache_capacity(CACHE)
                .skip_cache_capacity_check(true),
        )
        .build_from_nfa(nfa)
        .map_err(|error| anyhow!("{error}"))
}

#[derive(Clone, Copy)]
enum Frame {
    Visit(StateID, usize),
    Restore(usize, usize),
}

#[derive(Default)]
struct Visited {
    table: Vec<u64>,
    epoch: u64,
    count: usize,
}

const fn slot_of(key: u64, size: usize) -> usize {
    (key.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 20) as usize & (size - 1)
}

impl Visited {
    fn clear(&mut self) {
        self.count = 0;
        self.epoch += 1;
        if self.table.is_empty() || self.epoch == 1 << (64 - KEY_BITS) {
            self.epoch = 1;
            self.table.clear();
            self.table.resize(1024, 0);
        }
    }

    fn insert(&mut self, key: u64) -> bool {
        let tag = self.epoch << KEY_BITS | key;
        let mask = self.table.len() - 1;
        let mut slot = slot_of(key, self.table.len());
        loop {
            let found = self.table[slot];
            if found == tag {
                return false;
            }
            if found >> KEY_BITS != self.epoch {
                break;
            }
            slot = (slot + 1) & mask;
        }
        self.table[slot] = tag;
        self.count += 1;
        if self.count * 2 > self.table.len() {
            self.grow();
        }
        true
    }

    fn grow(&mut self) {
        let size = self.table.len() * 4;
        let old = std::mem::replace(&mut self.table, vec![0; size]);
        for tag in old {
            if tag >> KEY_BITS != self.epoch {
                continue;
            }
            let mut slot = slot_of(tag & ((1 << KEY_BITS) - 1), size);
            while self.table[slot] != 0 {
                slot = (slot + 1) & (size - 1);
            }
            self.table[slot] = tag;
        }
    }
}

struct Memory {
    forward: Cache,
    backward: Option<Cache>,
    visited: Visited,
    stack: Vec<Frame>,
}

type Memories = Pool<Memory, Box<dyn Fn() -> Memory + Send + Sync>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Groups(Vec<usize>);

impl Groups {
    pub const fn len(&self) -> usize {
        self.0.len() / 2
    }

    pub fn get(&self, group: usize) -> Option<(usize, usize)> {
        let (start, end) = (*self.0.get(group * 2)?, *self.0.get(group * 2 + 1)?);
        (start != NONE && end != NONE).then_some((start, end))
    }
}

impl std::fmt::Debug for Matcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Matcher").finish_non_exhaustive()
    }
}

pub struct Matcher {
    hir: Hir,
    forward: DFA,
    backward: OnceLock<Option<DFA>>,
    memories: Memories,
    looks: LookMatcher,
    slots: usize,
}

impl Matcher {
    pub fn new(hir: &Hir) -> Result<Self> {
        let hir = syntax::compact(hir);
        let forward = automaton(&hir, false)?;
        let template = forward.clone();
        Ok(Self {
            slots: forward.get_nfa().group_info().slot_len(),
            hir,
            forward,
            backward: OnceLock::new(),
            memories: Pool::new(Box::new(move || Memory {
                forward: template.create_cache(),
                backward: None,
                visited: Visited::default(),
                stack: Vec::new(),
            })),
            looks: LookMatcher::new(),
        })
    }

    pub fn from_pattern(pattern: &str) -> Result<Self> {
        Self::new(&syntax::parse(&go::translated(pattern)?)?)
    }

    pub fn any_of<S: AsRef<str>>(patterns: &[S]) -> Result<Self> {
        let parsed: Result<Vec<Hir>> = patterns
            .iter()
            .map(|pattern| syntax::parse(&go::translated(pattern.as_ref())?))
            .collect();
        Self::new(&syntax::without_groups(&Hir::alternation(parsed?)))
    }

    pub fn names(&self) -> impl Iterator<Item = Option<&str>> {
        self.forward
            .get_nfa()
            .group_info()
            .pattern_names(PatternID::ZERO)
    }

    pub fn is_match(&self, text: &[u8]) -> bool {
        self.is_match_in(text, 0, text.len())
    }

    pub fn is_match_in(&self, text: &[u8], start: usize, end: usize) -> bool {
        let input = Input::new(text).span(start..end).earliest(true);
        let mut memory = self.memories.get();
        self.forward
            .try_search_fwd(&mut memory.forward, &input)
            .is_ok_and(|found| found.is_some())
    }

    pub fn end_of_match_at(&self, text: &[u8], start: usize) -> Option<usize> {
        let input = Input::new(text)
            .span(start..text.len())
            .anchored(Anchored::Yes);
        let mut memory = self.memories.get();
        self.forward
            .try_search_fwd(&mut memory.forward, &input)
            .ok()
            .flatten()
            .map(|found| found.offset())
    }

    pub fn find(&self, text: &str) -> Option<(usize, usize)> {
        let start = *self.starts(text.as_bytes(), 0, text.len()).first()?;
        Some((start, self.end_of_match_at(text.as_bytes(), start)?))
    }

    pub fn starts(&self, text: &[u8], start: usize, end: usize) -> Vec<usize> {
        let backward = self
            .backward
            .get_or_init(|| automaton(&self.hir, true).ok());
        let mut out = Vec::new();
        let Some(backward) = backward else {
            return out;
        };
        let mut memory = self.memories.get();
        let cache = memory
            .backward
            .get_or_insert_with(|| backward.create_cache());
        let input = Input::new(text).span(start..end);
        let mut state = OverlappingState::start();
        while backward
            .try_search_overlapping_rev(cache, &input, &mut state)
            .is_ok()
        {
            let Some(found) = state.get_match() else {
                break;
            };
            if out.last() != Some(&found.offset()) {
                out.push(found.offset());
            }
        }
        out.reverse();
        out
    }

    pub fn groups(&self, text: &[u8], start: usize, end: usize) -> Groups {
        let mut slots = vec![NONE; self.slots.max(2)];
        slots[0] = start;
        slots[1] = end;
        if self.slots > 2 {
            let mut memory = self.memories.get();
            let Memory { visited, stack, .. } = &mut *memory;
            self.walk(text, (start, end), &mut slots, visited, stack);
        }
        Groups(slots)
    }

    fn walk(
        &self,
        text: &[u8],
        (start, end): (usize, usize),
        slots: &mut [usize],
        visited: &mut Visited,
        stack: &mut Vec<Frame>,
    ) {
        let nfa = self.forward.get_nfa();
        let many = nfa.states().len() as u64;
        visited.clear();
        stack.clear();
        stack.push(Frame::Visit(nfa.start_anchored(), start));
        while let Some(frame) = stack.pop() {
            let (mut id, mut at) = match frame {
                Frame::Restore(slot, old) => {
                    slots[slot] = old;
                    continue;
                }
                Frame::Visit(id, at) => (id, at),
            };
            loop {
                let next = match nfa.state(id) {
                    State::ByteRange { trans } => {
                        (at < end && trans.matches_byte(text[at])).then(|| {
                            at += 1;
                            trans.next
                        })
                    }
                    State::Sparse(sparse) => (at < end)
                        .then(|| sparse.matches_byte(text[at]))
                        .flatten()
                        .inspect(|_| at += 1),
                    State::Dense(dense) => (at < end)
                        .then(|| dense.matches_byte(text[at]))
                        .flatten()
                        .inspect(|_| at += 1),
                    State::Look { look, next } => {
                        self.looks.matches(*look, text, at).then_some(*next)
                    }
                    State::Union { alternates } => {
                        if visited.insert((at - start) as u64 * many + id.as_u64()) {
                            for alternate in alternates.iter().skip(1).rev() {
                                stack.push(Frame::Visit(*alternate, at));
                            }
                            alternates.first().copied()
                        } else {
                            None
                        }
                    }
                    State::BinaryUnion { alt1, alt2 } => visited
                        .insert((at - start) as u64 * many + id.as_u64())
                        .then(|| {
                            stack.push(Frame::Visit(*alt2, at));
                            *alt1
                        }),
                    State::Capture { next, slot, .. } => {
                        let slot = slot.as_usize();
                        if slot < slots.len() {
                            stack.push(Frame::Restore(slot, slots[slot]));
                            slots[slot] = at;
                        }
                        Some(*next)
                    }
                    State::Fail => None,
                    State::Match { .. } => {
                        if at == end {
                            return;
                        }
                        None
                    }
                };
                let Some(next) = next else {
                    break;
                };
                id = next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use regex::bytes::Regex;

    use super::Matcher;

    const PATTERNS: [&str; 9] = [
        r"(?i)\b(ab|a)(b*c?)\b",
        "(?:a|b)+?(c[^a]{0,3})",
        r"(?P<key>[a-c]{2})\s*[=:]\s*(?P<value>[^\s]{2,5})",
        "(?i:[sk]+)(x)?",
        "^a.*c$",
        r"(?m)^(b|c)[^\n]*$",
        "(a|ab)(c|bcd)?(d*)",
        r"[^a]\B(b|c)",
        "\u{fffd}?(a+)",
    ];
    const PARTS: [&str; 16] = [
        "a", "b", "c", "d", "A", "B", "s", "ſ", "k", "K", "x", " ", "\n", "=", "é", "\u{fffd}",
    ];

    fn sample(seed: usize) -> String {
        let mut state = seed * 7919 + 17;
        (0..seed % 19)
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12345) & 0x7fff_ffff;
                PARTS[(state >> 12) % PARTS.len()]
            })
            .collect()
    }

    #[test]
    fn agrees_with_the_regex_crate_on_every_start_and_group() {
        for pattern in PATTERNS {
            let translated = super::go::translated(pattern).unwrap();
            let official = Regex::new(&translated).unwrap();
            let matcher = Matcher::from_pattern(pattern).unwrap();
            for text in (0..600).map(sample) {
                let bytes = text.as_bytes();
                let mut starts = Vec::new();
                for start in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
                    let found = official
                        .captures_at(bytes, start)
                        .filter(|found| found.get(0).is_some_and(|whole| whole.start() == start));
                    let end = matcher.end_of_match_at(bytes, start);
                    let expected = found.as_ref().and_then(|found| found.get(0));
                    assert_eq!(end, expected.map(|whole| whole.end()), "{pattern} {text:?}");
                    let (Some(end), Some(found)) = (end, found) else {
                        continue;
                    };
                    starts.push(start);
                    let groups = matcher.groups(bytes, start, end);
                    assert_eq!(groups.len(), found.len());
                    for group in 0..groups.len() {
                        let expected = found.get(group).map(|part| (part.start(), part.end()));
                        assert_eq!(groups.get(group), expected, "{pattern} {text:?} {group}");
                    }
                }
                let mut found = matcher.starts(bytes, 0, bytes.len());
                found.retain(|at| text.is_char_boundary(*at));
                assert_eq!(found, starts, "{pattern} {text:?}");
                assert_eq!(matcher.is_match(bytes), official.is_match(bytes));
            }
        }
    }

    #[test]
    fn a_match_never_begins_inside_a_character() {
        let matcher = Matcher::from_pattern(r"\B").unwrap();
        assert!(!matcher.is_match("aéa".as_bytes()));
        assert_eq!(matcher.find("aéa"), None);
        assert_eq!(matcher.find("aéé"), Some((3, 3)));
    }

    #[test]
    fn any_of_several_patterns_finds_the_first_match() {
        let matcher = Matcher::any_of(&["(?P<n>b)+", "(?i)(?P<n>AB)", "c"]).unwrap();
        assert_eq!(matcher.find("xabb"), Some((1, 3)));
        assert_eq!(matcher.find("xAbb"), Some((1, 3)));
        assert_eq!(matcher.find("xBbb"), Some((2, 4)));
        assert_eq!(matcher.find("C"), None);
    }

    #[test]
    fn names_the_groups_in_order() {
        let matcher = Matcher::from_pattern(PATTERNS[2]).unwrap();
        let names: Vec<_> = matcher.names().collect();
        assert_eq!(names, [None, Some("key"), Some("value")]);
    }

    #[test]
    fn rejects_an_invalid_pattern() {
        assert!(Matcher::from_pattern("(").is_err());
    }
}
