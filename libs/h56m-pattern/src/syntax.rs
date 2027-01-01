use anyhow::{Result, anyhow};
use regex_syntax::Parser;
use regex_syntax::hir::{
    Capture, Class, ClassBytes, ClassBytesRange, ClassUnicode, Hir, HirKind, Look, Repetition,
};

use crate::{go, reader};

const PART: usize = 1024;

#[derive(Clone, Copy)]
struct Shape {
    groups: bool,
    shortens: bool,
}

pub fn read(source: &str) -> Result<Hir> {
    reader::read(source).map_or_else(|| parse(&go::translated(source)?), Ok)
}

pub fn parse(translated: &str) -> Result<Hir> {
    Parser::new()
        .parse(translated)
        .map_err(|error| anyhow!("{error}"))
}

pub fn compact(hir: &Hir, groups: bool) -> Hir {
    let shortens = !hir.properties().look_set().contains(Look::WordAsciiNegate);
    rebuilt(hir, Shape { groups, shortens })
}

fn rebuilt(hir: &Hir, shape: Shape) -> Hir {
    let part = |sub: &Hir| rebuilt(sub, shape);
    match hir.kind() {
        HirKind::Class(Class::Unicode(set)) if shape.shortens => {
            shortened(set).unwrap_or_else(|| hir.clone())
        }
        HirKind::Repetition(found) => Hir::repetition(found.with(part(&found.sub))),
        HirKind::Capture(found) if shape.groups => Hir::capture(Capture {
            index: found.index,
            name: found.name.clone(),
            sub: Box::new(part(&found.sub)),
        }),
        HirKind::Capture(found) => part(&found.sub),
        HirKind::Concat(subs) => Hir::concat(subs.iter().map(part).collect()),
        HirKind::Alternation(subs) => Hir::alternation(subs.iter().map(part).collect()),
        _ => hir.clone(),
    }
}

fn shortened(set: &ClassUnicode) -> Option<Hir> {
    let last = set.ranges().last()?;
    if last.start() > '\u{80}' || last.end() != char::MAX {
        return None;
    }
    let ascii = set.ranges().iter().filter(|range| range.start().is_ascii());
    let head = ascii.map(|range| (range.start() as u8, range.end().min('\x7f') as u8));
    Some(Hir::concat(vec![
        bytes(head.chain([(0xc2, 0xf4)])),
        Hir::repetition(Repetition {
            min: 0,
            max: None,
            greedy: true,
            sub: Box::new(bytes([(0x80, 0xbf)])),
        }),
    ]))
}

fn bytes(ranges: impl IntoIterator<Item = (u8, u8)>) -> Hir {
    let ranges = ranges.into_iter();
    Hir::class(Class::Bytes(ClassBytes::new(
        ranges.map(|(from, to)| ClassBytesRange::new(from, to)),
    )))
}

pub fn tail(hir: &Hir) -> Option<Hir> {
    let HirKind::Concat(parts) = hir.kind() else {
        return None;
    };
    let longest = (0..parts.len())
        .rev()
        .max_by_key(|at| parts[*at].properties().minimum_len())?;
    let tail = Hir::concat(parts[longest..].to_vec());
    (weight(&tail) < weight(hir) / 2).then_some(tail)
}

pub fn weight(hir: &Hir) -> usize {
    let subs = hir.kind().subs();
    let inside = subs.iter().map(weight).fold(PART, usize::saturating_add);
    match hir.kind() {
        HirKind::Literal(found) => PART * found.0.len(),
        HirKind::Class(Class::Unicode(set)) => PART * (1 + set.ranges().len()),
        HirKind::Class(Class::Bytes(set)) => PART * (1 + set.ranges().len()),
        HirKind::Repetition(found) => {
            let copies = found.max.unwrap_or(found.min).max(1);
            inside.saturating_mul(copies as usize)
        }
        _ => inside.saturating_add(PART * subs.len()),
    }
}

#[cfg(test)]
mod tests {
    use regex_automata::nfa::thompson::WhichCaptures;
    use regex_syntax::Parser;

    use super::{compact, parse, read, tail, weight};
    use crate::compiler::{Limits, compile};
    use crate::go::translated;
    use fastrand::Rng;

    const PATTERNS: [&str; 14] = [
        r"(?i)[\w.-]{0,50}?(?:adobe)(?:[ \t\w.-]{0,20})[\s'\x22]{0,3}(?:=|>|:{1,3}=)([a-f0-9]{32})(?:[\x60'\x22\s;]|\\[nr]|$)",
        r"\b((?:A3T[A-Z0-9]|AKIA|ASIA)[A-Z2-7]{16})\b",
        r"(?i:key)[^\n]*(?-i:End)k",
        "(?s).+(?m)^x$",
        "(?s:.)(?m:^y$)z$",
        r"[^\W_k-s]{2,}",
        "[[:alpha:]&&[^a-m]]",
        r"\p{Greek}+|[\pN]",
        "(?U)a+b+?",
        r"(?P<name>sk)-é\x{1F600}",
        "(?i)[^k]ſé",
        r"\Bfoo\B|^$",
        "-----BEGIN[ A-Z0-9_-]{0,100}PRIVATE KEY",
        "a{3}b{2,}c*d+e?|()",
    ];

    const PIECES: [&str; 62] = [
        "a",
        "k",
        "S",
        "é",
        "-",
        "]",
        "[",
        "{",
        "}",
        "^",
        "$",
        ".",
        "|",
        "|",
        ")",
        "(",
        "(",
        ")",
        ")",
        "*",
        "+",
        "?",
        "*?",
        "{2}",
        "{0,3}",
        "{1,}?",
        "{,2}",
        "{3,1}",
        "(?:",
        "(?i)",
        "(?i:",
        "(?s-m:",
        "(?m)",
        "(?P<n>",
        "(?<m>",
        r"\d",
        r"\W",
        r"\s",
        r"\S",
        r"\b",
        r"\B",
        r"\A",
        r"\z",
        r"\pL",
        r"\x41",
        r"\x{212a}",
        r"\n",
        r"\.",
        r"\<",
        r"\q",
        "[a-f]",
        "[^k]",
        r"[\w.-]",
        "[]a]",
        "[[:alpha:]-0]",
        "[^[:^digit:]]",
        r"[\S\x{e9}-\x{ff}]",
        "[+--]",
        "[a&&b]",
        "[a-",
        "[é-ü]",
        r"[^\n\]]",
    ];

    #[test]
    fn matches_the_official_translation() {
        for pattern in PATTERNS {
            let official = Parser::new().parse(&translated(pattern).unwrap()).unwrap();
            assert_eq!(read(pattern).unwrap(), official, "{pattern}");
        }
    }

    #[test]
    fn reads_what_the_official_parser_reads() {
        let mut random = Rng::with_seed(7);
        let mut read_directly = 0;
        for _ in 0..6000 {
            let pattern: String = (0..=random.usize(..7))
                .map(|_| random.choice(PIECES).unwrap())
                .collect();
            let found = super::reader::read(&pattern);
            read_directly += usize::from(found.is_some());
            if let Some(found) = found {
                let official = translated(&pattern).and_then(|pattern| parse(&pattern));
                assert_eq!(found, official.unwrap(), "{pattern}");
            }
        }
        assert!(read_directly > 2000, "{read_directly}");
    }

    #[test]
    fn reads_nested_groups_as_deep_as_the_official_parser() {
        let nested = |depth| format!("{}a{}", "(".repeat(depth), ")".repeat(depth));
        for depth in [1, 40, 41, 200] {
            assert_eq!(
                read(&nested(depth)).unwrap(),
                parse(&nested(depth)).unwrap()
            );
        }
        assert!(read(&nested(100_000)).is_err());
    }

    #[test]
    fn a_tail_is_the_longest_part_and_what_follows() {
        let tail_of = |pattern: &str| tail(&read(pattern).unwrap());
        let head = "(?i)(?:api|key)[a-z ]{0,20}[=:]";
        let found = tail_of(&format!("{head}([0-9a-f]{{32}})(?:x|$)"));
        assert_eq!(found, Some(read("(?i)([0-9a-f]{32})(?:x|$)").unwrap()));
        assert_eq!(tail_of("[a-f]{9}[0-9]{3}"), None);
        assert_eq!(tail_of("[a-f]{9}|b[0-9]{30}"), None);
    }

    #[test]
    fn the_weight_is_a_limit_that_no_automaton_exceeds() {
        let mut random = Rng::with_seed(11);
        for _ in 0..1500 {
            let pattern: String = (0..=random.usize(..7))
                .map(|_| random.choice(PIECES).unwrap())
                .collect();
            let Ok(hir) = read(&pattern) else {
                continue;
            };
            let limits = Limits {
                nfa: weight(&hir),
                cache: 0,
            };
            let built = compile(&compact(&hir, true), false, WhichCaptures::All, limits);
            assert!(built.is_ok(), "{pattern}");
        }
    }

    #[test]
    fn a_check_reports_the_syntax_error() {
        assert!(read("[a-z]+").is_ok());
        assert!(read("[a-z").unwrap_err().to_string().contains("unclosed"));
        for refused in [r"\pY", r"[a\pY]", "(?-u:[^a])", r"(?-u)\xff"] {
            assert!(read(refused).is_err(), "{refused}");
            assert!(Parser::new().parse(refused).is_err(), "{refused}");
        }
        for fine in [r"\pL", r"(?-u:\b)a", "(?-u:a)"] {
            assert!(read(fine).is_ok(), "{fine}");
        }
    }
}
