use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::LazyLock;

use regex_syntax::hir::{Class, ClassUnicodeRange, Hir, HirKind};

use crate::table::Table;

static RANKS: Table = Table(include_bytes!(concat!(env!("OUT_DIR"), "/ranks.bin")));

static LETTERS: LazyLock<Vec<ClassUnicodeRange>> = LazyLock::new(|| ranges(r"\p{L}"));
static NUMBERS: LazyLock<Vec<ClassUnicodeRange>> = LazyLock::new(|| ranges(r"\p{N}"));

const NO_RANK: u32 = u32::MAX;
const DIGITS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Letter,
    Number,
    Space,
    Other,
}

fn ranges(class: &str) -> Vec<ClassUnicodeRange> {
    match regex_syntax::parse(class).map(Hir::into_kind) {
        Ok(HirKind::Class(Class::Unicode(class))) => class.ranges().to_vec(),
        _ => Vec::new(),
    }
}

fn holds(ranges: &[ClassUnicodeRange], c: char) -> bool {
    let place = ranges.partition_point(|range| range.end() < c);
    ranges.get(place).is_some_and(|range| range.start() <= c)
}

fn kind_of(c: char) -> Kind {
    if c.is_ascii() {
        return match c {
            'a'..='z' | 'A'..='Z' => Kind::Letter,
            '0'..='9' => Kind::Number,
            '\t'..='\r' | ' ' => Kind::Space,
            _ => Kind::Other,
        };
    }
    if holds(&LETTERS, c) {
        Kind::Letter
    } else if holds(&NUMBERS, c) {
        Kind::Number
    } else if c.is_whitespace() {
        Kind::Space
    } else {
        Kind::Other
    }
}

fn run_of(text: &str, kind: Kind) -> usize {
    text.find(|c| kind_of(c) != kind).unwrap_or(text.len())
}

fn contraction(text: &str) -> Option<usize> {
    let rest = text.strip_prefix('\'')?;
    let mut chars = rest.chars();
    let first = chars.next()?.to_ascii_lowercase();
    if matches!(first, 's' | 'ſ' | 't' | 'm' | 'd') {
        return Some(1 + first.len_utf8());
    }
    let second = chars.next()?.to_ascii_lowercase();
    matches!((first, second), ('r' | 'v', 'e') | ('l', 'l')).then_some(3)
}

fn spaces(text: &str) -> usize {
    let run = &text[..run_of(text, Kind::Space)];
    if let Some(at) = run.rfind(['\r', '\n']) {
        return at + 1;
    }
    let last = run.chars().next_back().map_or(0, char::len_utf8);
    if run.len() == text.len() || run.len() == last {
        run.len()
    } else {
        run.len() - last
    }
}

fn piece_len(text: &str) -> usize {
    if let Some(len) = contraction(text) {
        return len;
    }
    let Some(first) = text.chars().next() else {
        return 0;
    };
    let kind = kind_of(first);
    let lead = match kind {
        Kind::Letter => 0,
        Kind::Space | Kind::Other if !matches!(first, '\r' | '\n') => first.len_utf8(),
        _ => text.len(),
    };
    let letters = run_of(&text[lead..], Kind::Letter);
    if letters > 0 {
        return lead + letters;
    }
    if kind == Kind::Number {
        let digits = &text[..run_of(text, Kind::Number)];
        return digits
            .char_indices()
            .nth(DIGITS)
            .map_or(digits.len(), |(at, _)| at);
    }
    let lead = usize::from(first == ' ');
    let others = run_of(&text[lead..], Kind::Other);
    if others > 0 {
        let end = lead + others;
        let breaks = text[end..]
            .find(|c| !matches!(c, '\r' | '\n'))
            .unwrap_or(text.len() - end);
        return end + breaks;
    }
    spaces(text)
}

#[derive(Clone, Copy)]
struct Part {
    before: usize,
    end: usize,
    rank: u32,
}

#[derive(Default)]
struct Merge {
    parts: Vec<Part>,
    lowest: BinaryHeap<Reverse<(u32, usize)>>,
}

impl Merge {
    fn rank(&mut self, piece: &[u8], start: usize) {
        let end = self.parts[start].end;
        let rank = self
            .parts
            .get(end)
            .and_then(|next| RANKS.get(&piece[start..next.end]))
            .unwrap_or(NO_RANK);
        self.parts[start].rank = rank;
        if rank != NO_RANK {
            self.lowest.push(Reverse((rank, start)));
        }
    }

    fn count(&mut self, piece: &[u8]) -> usize {
        if piece.len() == 1 || RANKS.get(piece).is_some() {
            return 1;
        }
        self.parts.clear();
        self.parts.extend((0..piece.len()).map(|start| Part {
            before: start.saturating_sub(1),
            end: start + 1,
            rank: NO_RANK,
        }));
        for start in 0..piece.len() {
            self.rank(piece, start);
        }
        let mut tokens = piece.len();
        while let Some(Reverse((rank, start))) = self.lowest.pop() {
            let Part {
                before,
                end: middle,
                rank: current,
            } = self.parts[start];
            if current != rank {
                continue;
            }
            let end = self.parts[middle].end;
            self.parts[start].end = end;
            self.parts[middle].rank = NO_RANK;
            if let Some(next) = self.parts.get_mut(end) {
                next.before = start;
            }
            self.rank(piece, start);
            if start > 0 {
                self.rank(piece, before);
            }
            tokens -= 1;
        }
        tokens
    }
}

pub fn count(text: &str) -> usize {
    let mut merge = Merge::default();
    let mut rest = text;
    let mut tokens = 0;
    while !rest.is_empty() {
        let (piece, after) = rest.split_at(piece_len(rest));
        tokens += merge.count(piece.as_bytes());
        rest = after;
    }
    tokens
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use tiktoken_rs::CoreBPE;

    use super::count;
    use fastrand::Rng;

    static OFFICIAL: LazyLock<CoreBPE> =
        LazyLock::new(|| tiktoken_rs::cl100k_base().expect("cl100k"));

    const PARTS: [&str; 44] = [
        "a", "e", "s", "S", "t", "re", "VE", "ll", "D", "m", "the", "Token", "key", "ing", "xQ",
        "Zk9", "0", "7", "12", "345", "'", "'", "\"", " ", " ", "  ", "\t", "\n", "\r\n", "\r",
        "-", "_", "/", "+", "==", "$(", ".", "\u{0}", "ſ", "é", "日本", "٣", "\u{a0}", "🎄",
    ];

    fn sample(seed: u64) -> String {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut next = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as usize % below
        };
        (0..=next(24)).map(|_| PARTS[next(PARTS.len())]).collect()
    }

    #[test]
    fn counts_as_many_tokens_as_the_official_encoder() {
        for seed in 0..60_000 {
            let text = sample(seed);
            assert_eq!(
                count(&text),
                OFFICIAL.encode_ordinary(&text).len(),
                "{text:?}"
            );
        }
    }

    #[test]
    fn counts_the_tokens_of_a_long_run_of_letters() {
        let mut random = Rng::with_seed(3);
        for length in [64, 500, 3_000] {
            let text = (0..length)
                .map(|_| random.choice(["a", "b", "e", "s", "t", "Q"]).unwrap())
                .collect::<String>();
            assert_eq!(count(&text), OFFICIAL.encode_ordinary(&text).len());
        }
    }

    #[test]
    fn counts_no_token_in_an_empty_text() {
        assert_eq!(count(""), 0);
    }
}
