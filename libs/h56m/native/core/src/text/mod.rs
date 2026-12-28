mod entropy;
mod go;
mod table;
mod tokens;

use std::borrow::Cow;

pub use entropy::{entropy, letter_entropy};
pub use go::{
    decimal, decoded, from_base64, length, lower, replace, source_offset, split, trim, upper,
};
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
    (tokens > 0).then_some(analyzed.len() as f64 / tokens as f64)
}

pub fn token_ratio(secret: &[u8]) -> f64 {
    ratio_of(&analyzed(secret)).unwrap_or(0.0)
}

fn contains_word(text: &[u8], shortest: usize) -> bool {
    let text = lower(text);
    let text = text.as_bytes();
    (0..text.len()).any(|start| {
        (start + shortest..=text.len().min(start + LONGEST_WORD))
            .any(|end| WORDS.get(&text[start..end]).is_some())
    })
}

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
