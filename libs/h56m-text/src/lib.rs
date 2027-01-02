mod entropy;
mod float;
mod go;
mod lines;
mod range;
mod table;
mod tokens;

use std::borrow::Cow;

pub use entropy::{entropy, letter_entropy};
pub use float::float;
pub use go::{
    decimal, decoded, from_base64, length, lower, replace, source_offset, split, trim, upper,
};
pub use lines::{Columns, Lines, line_end, line_start, lines_after, lines_before};
pub use range::joined;
use table::Table;

static WORDS: Table = Table(include_bytes!(concat!(env!("OUT_DIR"), "/words.bin")));

const LONGEST_WORD: usize = 14;

fn analyzed(secret: &[u8]) -> Cow<'_, [u8]> {
    let breaks = |byte: &u8| matches!(byte, b'\n' | b'\r');
    if secret.len() < 20 && secret.iter().any(breaks) {
        secret
            .iter()
            .copied()
            .filter(|byte| !breaks(byte))
            .collect()
    } else {
        Cow::Borrowed(secret)
    }
}

fn ratio_of(analyzed: &[u8]) -> Option<f64> {
    let tokens = tokens::count(&decoded(analyzed));
    (tokens > 0).then_some(float(analyzed.len() as u64) / float(tokens as u64))
}

#[must_use]
pub fn token_ratio(secret: &[u8]) -> f64 {
    ratio_of(&analyzed(secret)).unwrap_or(0.0)
}

fn starts_with_word(letters: &[u8], shortest: usize) -> bool {
    let mut hash = table::EMPTY;
    letters
        .iter()
        .take(LONGEST_WORD)
        .zip(1..)
        .any(|(letter, end)| {
            hash = table::mixed(hash, *letter);
            end >= shortest && WORDS.find(&letters[..end], table::folded(hash)).is_some()
        })
}

fn contains_word(text: &[u8], shortest: usize) -> bool {
    lower(text)
        .as_bytes()
        .split(|byte| !byte.is_ascii_lowercase())
        .any(|letters| {
            (shortest..=letters.len())
                .any(|end| starts_with_word(&letters[end - shortest..], shortest))
        })
}

#[must_use]
pub fn fails_token_efficiency(secret: &[u8]) -> bool {
    let analyzed = analyzed(secret);
    let Some(ratio) = ratio_of(&analyzed) else {
        return false;
    };
    if ratio >= 2.5 || contains_word(&analyzed, 5) {
        return true;
    }
    ratio >= 2.1 && analyzed.len() < 12 && contains_word(&analyzed, 4)
}

#[cfg(test)]
mod tests {
    use super::{LONGEST_WORD, WORDS, contains_word, fails_token_efficiency, token_ratio};
    use fastrand::Rng;

    #[test]
    fn finds_the_words_that_every_slice_of_the_text_holds() {
        const PIECES: [&str; 14] = [
            "house", "Tree", "secr", "et", "a", "Q", "z", "7", "-", "ord", "wOr", "\u{212a}", "é",
            "ing",
        ];
        let mut random = Rng::with_seed(11);
        for _ in 0..5_000 {
            let text = (0..random.usize(..6))
                .map(|_| random.choice(PIECES).unwrap())
                .collect::<String>();
            let lower = text.to_lowercase();
            for shortest in [4, 5] {
                let plain = (0..lower.len()).any(|start| {
                    (start + shortest..=lower.len().min(start + LONGEST_WORD))
                        .any(|end| WORDS.get(&lower.as_bytes()[start..end]).is_some())
                });
                assert_eq!(contains_word(text.as_bytes(), shortest), plain, "{text}");
            }
        }
    }

    #[test]
    fn a_word_fails_and_random_letters_pass() {
        assert!(fails_token_efficiency(b"7Qx-House-9zK"));
        assert!(!fails_token_efficiency(b"7Qx9zKq2Vb8Jw"));
        assert!(!fails_token_efficiency(b""));
    }

    #[test]
    fn text_that_needs_few_tokens_fails_and_a_short_word_counts_only_in_short_text() {
        for (secret, fails) in [
            ("ia077", true),
            ("m84entoYW", false),
            ("anjecx7sdBat", false),
            ("BluePid3q", true),
            ("YEETbaBlueAy", false),
            ("Blue4sYtXP", false),
        ] {
            assert_eq!(fails_token_efficiency(secret.as_bytes()), fails, "{secret}");
        }
    }

    #[test]
    fn the_ratio_is_bytes_for_each_token_and_a_short_secret_loses_its_line_breaks() {
        let ratio = |secret: &str| token_ratio(secret.as_bytes()).to_bits();
        assert_eq!(ratio("ia077"), 2.5_f64.to_bits());
        assert_eq!(ratio("m84entoYW"), 2.25_f64.to_bits());
        assert_eq!(ratio(""), 0.0_f64.to_bits());
        assert_eq!(ratio("\n"), 0.0_f64.to_bits());
        let (short, long) = ("m84entoYWm84entoYW", "m84entoYWm84entoYWm");
        for breaks in ["\n", "\r"] {
            assert_eq!(ratio(&format!("{breaks}{short}")), ratio(short));
            assert_ne!(ratio(&format!("{breaks}{long}")), ratio(long));
        }
    }
}
