use std::sync::LazyLock;

use regex::Regex;

use super::table::Table;

static RANKS: Table = Table(include_bytes!(concat!(env!("OUT_DIR"), "/ranks.bin")));

static LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{L}$").expect("letters"));
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{N}$").expect("numbers"));

const NO_RANK: u32 = u32::MAX;
const DIGITS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Letter,
    Number,
    Space,
    Other,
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
    let mut buffer = [0; 4];
    let text: &str = c.encode_utf8(&mut buffer);
    if LETTER.is_match(text) {
        Kind::Letter
    } else if NUMBER.is_match(text) {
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

fn merged(piece: &[u8]) -> usize {
    let rank = |start: usize, end: usize| RANKS.get(&piece[start..end]).unwrap_or(NO_RANK);
    if piece.len() == 1 || rank(0, piece.len()) != NO_RANK {
        return 1;
    }
    let mut cuts: Vec<usize> = (0..=piece.len()).collect();
    let mut ranks: Vec<u32> = cuts.windows(3).map(|cut| rank(cut[0], cut[2])).collect();
    while let Some((at, lowest)) = ranks.iter().copied().enumerate().min_by_key(|(_, r)| *r) {
        if lowest == NO_RANK {
            break;
        }
        cuts.remove(at + 1);
        ranks.remove(at);
        if at < ranks.len() {
            ranks[at] = rank(cuts[at], cuts[at + 2]);
        }
        if at > 0 {
            ranks[at - 1] = rank(cuts[at - 1], cuts[at + 1]);
        }
    }
    cuts.len() - 1
}

pub fn count(text: &str) -> usize {
    let mut rest = text;
    let mut tokens = 0;
    while !rest.is_empty() {
        let (piece, after) = rest.split_at(piece_len(rest));
        tokens += merged(piece.as_bytes());
        rest = after;
    }
    tokens
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use tiktoken_rs::CoreBPE;

    use super::count;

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
    fn counts_no_token_in_an_empty_text() {
        assert_eq!(count(""), 0);
    }
}
