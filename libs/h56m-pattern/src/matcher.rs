use std::sync::OnceLock;

use anyhow::{Result, anyhow};
use regex_automata::PatternID;
use regex_automata::nfa::thompson::{NFA, WhichCaptures};
use regex_syntax::hir::Hir;

use crate::automaton::Automaton;
use crate::compiler::{Limits, compile};
use crate::groups::{Groups, trace};
use crate::syntax;

const LIMITS: Limits = Limits {
    nfa: 1 << 28,
    cache: 1 << 26,
};

type Lazy<T> = OnceLock<Option<T>>;
type Traced = OnceLock<Result<NFA, String>>;

impl std::fmt::Debug for Matcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Matcher").finish_non_exhaustive()
    }
}

pub struct Matcher {
    hir: Hir,
    is_heavy: bool,
    limits: Limits,
    tail: Lazy<Automaton>,
    forward: Lazy<Automaton>,
    backward: Lazy<Automaton>,
    traced: Traced,
}

impl Matcher {
    #[must_use]
    pub fn of(hir: Hir) -> Self {
        Self::within(hir, LIMITS)
    }

    fn within(hir: Hir, limits: Limits) -> Self {
        Self {
            is_heavy: syntax::weight(&hir) > limits.nfa,
            hir,
            limits,
            tail: OnceLock::new(),
            forward: OnceLock::new(),
            backward: OnceLock::new(),
            traced: OnceLock::new(),
        }
    }

    pub fn checked(self) -> Result<Self> {
        self.check()?;
        Ok(self)
    }

    pub fn check(&self) -> Result<()> {
        if self.is_heavy {
            self.traced().map_err(|error| anyhow!("{error}"))?;
        }
        Ok(())
    }

    pub const fn hir(&self) -> &Hir {
        &self.hir
    }

    #[cfg(test)]
    pub fn from_pattern(pattern: &str) -> Result<Self> {
        Self::of(syntax::read(pattern)?).checked()
    }

    pub fn any_of<S: AsRef<str>>(patterns: &[S]) -> Result<Self> {
        let read: Result<Vec<Hir>> = patterns
            .iter()
            .map(|pattern| syntax::read(pattern.as_ref()))
            .collect();
        Self::of(syntax::compact(&Hir::alternation(read?), false)).checked()
    }

    fn automaton(&self, reverse: bool) -> Option<&Automaton> {
        let place = if reverse {
            &self.backward
        } else {
            &self.forward
        };
        let build = || {
            let hir = syntax::compact(&self.hir, false);
            Automaton::new(&hir, reverse, self.limits).ok()
        };
        place.get_or_init(build).as_ref()
    }

    fn tail(&self) -> Option<&Automaton> {
        let build = || {
            let hir = syntax::compact(&syntax::tail(&self.hir)?, false);
            Automaton::new(&hir, false, self.limits).ok()
        };
        self.tail.get_or_init(build).as_ref()
    }

    fn traced(&self) -> Result<&NFA, &String> {
        let build = || traced(&self.hir, self.limits).map_err(|error| format!("{error:#}"));
        self.traced.get_or_init(build).as_ref()
    }

    pub fn names(&self) -> impl Iterator<Item = Option<&str>> {
        self.traced()
            .into_iter()
            .flat_map(|nfa| nfa.group_info().pattern_names(PatternID::ZERO))
    }

    pub fn is_match(&self, text: &[u8]) -> bool {
        self.is_match_in(text, 0, text.len())
    }

    pub fn is_match_in(&self, text: &[u8], start: usize, end: usize) -> bool {
        let found = |part: &Automaton| part.exists(text, start, end);
        self.tail().is_none_or(found) && self.automaton(false).is_some_and(found)
    }

    pub fn end_of_match_at(&self, text: &[u8], start: usize) -> Option<usize> {
        self.automaton(false)?.end(text, start, text.len())
    }

    pub fn matches(&self, text: &[u8], starts: &[usize]) -> Vec<(usize, usize)> {
        self.automaton(false)
            .map_or_default(|forward| forward.matches(text, starts))
    }

    pub fn find(&self, text: &str) -> Option<(usize, usize)> {
        let start = *self.starts(text.as_bytes(), 0, text.len()).first()?;
        Some((start, self.end_of_match_at(text.as_bytes(), start)?))
    }

    pub fn starts(&self, text: &[u8], start: usize, end: usize) -> Vec<usize> {
        self.automaton(true).map_or_else(
            || self.starts_forward(text, start, end),
            |backward| backward.starts(text, start, end),
        )
    }

    fn starts_forward(&self, text: &[u8], start: usize, end: usize) -> Vec<usize> {
        let matches = |forward: &Automaton, at| forward.end(text, at, end).is_some();
        let forward = self.automaton(false);
        (start..=end)
            .filter(|at| forward.is_some_and(|forward| matches(forward, *at)))
            .collect()
    }

    pub fn groups(&self, text: &[u8], start: usize, end: usize) -> Groups {
        let has_groups = self.hir.properties().explicit_captures_len() > 0;
        let nfa = has_groups.then(|| self.traced().ok()).flatten();
        trace(nfa, text, start, end)
    }
}

fn traced(hir: &Hir, limits: Limits) -> Result<NFA> {
    let hir = syntax::compact(hir, true);
    compile(&hir, false, WhichCaptures::All, limits)
}

#[cfg(test)]
mod tests {
    use regex::bytes::Regex;

    use super::{LIMITS, Limits, Matcher, syntax};
    use crate::go::translated;
    use fastrand::Rng;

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
            let translated = translated(pattern).unwrap();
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
                    assert_eq!(groups.count(), found.len());
                    for group in 0..groups.count() {
                        let expected = found.get(group).map(|part| (part.start(), part.end()));
                        assert_eq!(groups.get(group), expected, "{pattern} {text:?} {group}");
                    }
                }
                let mut found = matcher.starts(bytes, 0, bytes.len());
                assert_eq!(found, matcher.starts_forward(bytes, 0, bytes.len()));
                found.retain(|at| text.is_char_boundary(*at));
                assert_eq!(found, starts, "{pattern} {text:?}");
                let apart = official
                    .find_iter(bytes)
                    .map(|found| (found.start(), found.end()));
                assert_eq!(matcher.matches(bytes, &starts), apart.collect::<Vec<_>>());
                assert_eq!(matcher.is_match(bytes), official.is_match(bytes));
            }
        }
    }

    const RARE: [&str; 8] = [
        r"(?i)(?:key|token)[ \w.-]{0,20}[=:]([0-9a-c]{12})(?:[;\s]|$)",
        r"\bk[0-9a-c]{9}\b",
        "(?m)^(b|c)[^\n]{20}$",
        r"[^a]{12}\Bk",
        "(?s)a.{30}=k",
        "(?i)s{3}",
        r"\A[0-9a-c]{3,}|=(ab|k)+$",
        "(a|b){14}(c|k)?",
    ];
    const COMMON: [&str; 14] = [
        "a", "b", "c", "0", "1", "abc", "k", "S", "ſ", "\n", " ", "=", "key", "é",
    ];

    fn long(random: &mut Rng) -> String {
        let parts = 80 + random.usize(..500);
        let kinds = 2 + random.usize(..COMMON.len() - 1);
        (0..parts).map(|_| COMMON[random.usize(..kinds)]).collect()
    }

    #[test]
    fn a_long_window_matches_when_a_match_starts_in_it() {
        let mut random = Rng::with_seed(3);
        let mut found = [0; 2];
        for pattern in RARE {
            let matcher = Matcher::from_pattern(pattern).unwrap();
            for _ in 0..60 {
                let text = long(&mut random);
                let text = text.as_bytes();
                let start = random.usize(..text.len() / 2);
                let end = text.len() - random.usize(..text.len() / 4);
                let starts = matcher.starts(text, start, end);
                let is_match = matcher.is_match_in(text, start, end);
                assert_eq!(is_match, !starts.is_empty(), "{pattern} {text:?}");
                found[usize::from(is_match)] += 1;
            }
        }
        assert!(found.iter().all(|times| *times > 40), "{found:?}");
    }

    #[test]
    fn a_small_cache_gives_the_same_answers() {
        let mut random = Rng::with_seed(5);
        for pattern in RARE {
            let hir = syntax::read(pattern).unwrap();
            let small = Matcher::within(hir.clone(), Limits { cache: 0, ..LIMITS });
            let matcher = Matcher::of(hir);
            for _ in 0..20 {
                let text = long(&mut random);
                let text = text.as_bytes();
                assert_eq!(small.is_match(text), matcher.is_match(text), "{pattern}");
                let starts = small.starts(text, 0, text.len());
                assert_eq!(starts, matcher.starts(text, 0, text.len()), "{pattern}");
                for start in starts {
                    let end = small.end_of_match_at(text, start);
                    assert_eq!(end, matcher.end_of_match_at(text, start), "{pattern}");
                }
            }
        }
    }

    #[test]
    fn a_pattern_too_large_to_read_backwards_still_finds_its_starts() {
        let hir = syntax::read(r"\pL{2}[0-9]|\bk").unwrap();
        let limits = Limits {
            nfa: 40_000,
            ..LIMITS
        };
        let matcher = Matcher::within(hir.clone(), limits);
        assert!(matcher.automaton(true).is_none());
        let text = "aé1 k éé2 xé 字é3k";
        let whole = Matcher::of(hir);
        let starts = matcher.starts(text.as_bytes(), 0, text.len());
        assert_eq!(starts, whole.starts(text.as_bytes(), 0, text.len()));
        assert_eq!(starts, [0, 5, 7, 17]);
        assert_eq!(matcher.starts(text.as_bytes(), 1, 12), [5, 7]);
        assert_eq!(matcher.find(text), Some((0, 4)));
    }

    #[test]
    fn refuses_a_pattern_too_large_to_read_forwards() {
        let hir = syntax::read(r"\pL{2}").unwrap();
        let limits = Limits {
            nfa: 1000,
            ..LIMITS
        };
        let refusal = Matcher::within(hir, limits)
            .check()
            .unwrap_err()
            .to_string();
        assert!(refusal.contains("exceeded limit of 1000"), "{refusal}");
    }

    #[test]
    fn a_letter_folds_outside_ascii_unless_the_pattern_is_not_unicode() {
        for (pattern, kelvin, long_s) in [
            ("(?i)[ks]", true, true),
            (r"(?i)[ks]\pN?", true, true),
            ("(?i-u)k|s", false, false),
            (r"(?i-u)(?:k|s)(?u:\pN)?", false, false),
            ("(?i)(?-u:k)|s", false, true),
        ] {
            let matcher = Matcher::from_pattern(pattern).unwrap();
            assert!(matcher.is_match(b"K"), "{pattern}");
            assert_eq!(matcher.is_match("\u{212a}".as_bytes()), kelvin, "{pattern}");
            assert_eq!(matcher.is_match("\u{17f}".as_bytes()), long_s, "{pattern}");
        }
    }

    #[test]
    fn matches_never_overlap() {
        let matcher = Matcher::from_pattern("aa?|b*").unwrap();
        assert_eq!(matcher.matches(b"aaa", &[0, 1, 2]), [(0, 2), (2, 3)]);
        assert_eq!(matcher.matches(b"aaa", &[1]), [(1, 3)]);
        assert_eq!(matcher.matches(b"cbb", &[0, 1, 2]), [(0, 0), (1, 3)]);
        assert_eq!(matcher.matches(b"bc", &[0, 1, 2]), [(0, 1), (2, 2)]);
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
    fn a_pattern_without_groups_is_not_searched_for_them() {
        for (pattern, is_traced) in [("a(?:b|c)+", false), ("a(b|c)+", true)] {
            let matcher = Matcher::from_pattern(pattern).unwrap();
            assert_eq!(matcher.groups(b"abcb", 0, 4).get(0), Some((0, 4)));
            assert_eq!(matcher.traced.get().is_some(), is_traced, "{pattern}");
        }
    }

    #[test]
    fn groups_are_found_without_trying_every_way_to_match() {
        let matcher = Matcher::from_pattern("((?:a|aa)+)x|(a+)y").unwrap();
        let text = format!("{}y", "a".repeat(400));
        let groups = matcher.groups(text.as_bytes(), 0, text.len());
        assert_eq!(groups.get(1), None);
        assert_eq!(groups.get(2), Some((0, 400)));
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
