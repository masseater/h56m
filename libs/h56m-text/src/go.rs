use std::borrow::Cow;

use anyhow::{Result, anyhow};
use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{GeneralPurpose, GeneralPurposeConfig};
use memchr::memmem;

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
);

struct Runes<'a>(&'a [u8]);

impl Iterator for Runes<'_> {
    type Item = (char, usize);

    fn next(&mut self) -> Option<Self::Item> {
        let width = match self.0.first()? {
            0..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => 0,
        };
        let known = self
            .0
            .get(..width)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|text| text.chars().next());
        let (rune, width) = known.map_or((char::REPLACEMENT_CHARACTER, 1), |rune| (rune, width));
        self.0 = &self.0[width..];
        Some((rune, width))
    }
}

pub fn decoded(text: &[u8]) -> Cow<'_, str> {
    std::str::from_utf8(text).map_or_else(
        |_| Runes(text).map(|(rune, _)| rune).collect(),
        Cow::Borrowed,
    )
}

#[must_use]
pub fn source_offset(text: &[u8], decoded: usize) -> usize {
    let mut passed = 0;
    Runes(text)
        .take_while(|(rune, _)| {
            passed += rune.len_utf8();
            passed <= decoded
        })
        .map(|(_, width)| width)
        .sum()
}

#[must_use]
pub fn length(text: &[u8]) -> usize {
    std::str::from_utf8(text).map_or_else(|_| Runes(text).count(), |text| text.chars().count())
}

fn lower_rune(rune: char) -> char {
    let mut mapped = rune.to_lowercase();
    match (mapped.next(), mapped.next()) {
        (Some(one), None) => one,
        _ if rune == '\u{130}' => 'i',
        _ => rune,
    }
}

fn upper_rune(rune: char) -> char {
    let mut mapped = rune.to_uppercase();
    if let (Some(one), None) = (mapped.next(), mapped.next()) {
        return one;
    }
    let shift = match rune {
        '\u{1f80}'..='\u{1f87}' | '\u{1f90}'..='\u{1f97}' | '\u{1fa0}'..='\u{1fa7}' => 8,
        '\u{1fb3}' | '\u{1fc3}' | '\u{1ff3}' => 9,
        _ => 0,
    };
    char::from_u32(rune as u32 + shift).unwrap_or(rune)
}

pub fn lower(text: &[u8]) -> String {
    let text = decoded(text);
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        text.chars().map(lower_rune).collect()
    }
}

pub fn upper(text: &[u8]) -> String {
    decoded(text).chars().map(upper_rune).collect()
}

#[must_use]
pub fn trim(text: &[u8]) -> &[u8] {
    let mut at = 0;
    let mut start = None;
    let mut end = 0;
    for (rune, width) in Runes(text) {
        if !rune.is_whitespace() {
            start.get_or_insert(at);
            end = at + width;
        }
        at += width;
    }
    &text[start.unwrap_or(end)..end]
}

fn pieces(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    Runes(text).scan(0, |at, (_, width)| {
        let start = *at;
        *at += width;
        Some(&text[start..*at])
    })
}

#[must_use]
pub fn split<'a>(text: &'a [u8], separator: &[u8]) -> Vec<&'a [u8]> {
    if separator.is_empty() {
        return pieces(text).collect();
    }
    let mut parts = Vec::new();
    let mut from = 0;
    for at in memmem::find_iter(text, separator) {
        parts.push(&text[from..at]);
        from = at + separator.len();
    }
    parts.push(&text[from..]);
    parts
}

#[must_use]
pub fn replace(text: &[u8], from: &[u8], to: &[u8], times: i64) -> Vec<u8> {
    let times = usize::try_from(times).unwrap_or(usize::MAX);
    if from.is_empty() {
        let mut out = Vec::with_capacity(text.len());
        for (index, piece) in std::iter::once(&text[..0]).chain(pieces(text)).enumerate() {
            out.extend_from_slice(piece);
            if index < times {
                out.extend_from_slice(to);
            }
        }
        return out;
    }
    let mut out = Vec::with_capacity(text.len());
    let mut done = 0;
    for at in memmem::find_iter(text, from).take(times) {
        out.extend_from_slice(&text[done..at]);
        out.extend_from_slice(to);
        done = at + from.len();
    }
    out.extend_from_slice(&text[done..]);
    out
}

pub fn from_base64(text: &[u8]) -> Result<Vec<u8>> {
    let written: Vec<u8> = text
        .iter()
        .copied()
        .filter(|byte| !matches!(byte, b'\r' | b'\n'))
        .collect();
    BASE64
        .decode(written)
        .map_err(|_| anyhow!("fromBase64 takes base64 text"))
}

#[must_use]
pub fn decimal(number: f64) -> String {
    if number.is_nan() {
        return "NaN".to_owned();
    }
    if number.is_infinite() {
        return if number > 0.0 { "+Inf" } else { "-Inf" }.to_owned();
    }
    let nearest = |rounded: String, shortest: String| {
        let is_exact = rounded.parse() == Ok(number);
        if is_exact { rounded } else { shortest }
    };
    let shortest = format!("{number:e}");
    let (digits, exponent) = shortest.split_once('e').unwrap_or((&shortest, "0"));
    let places = digits.split_once('.').map_or(0, |(_, after)| after.len());
    let exponent = exponent.parse::<isize>().unwrap_or_default();
    if (-4..6).contains(&exponent) {
        let places = places.saturating_add_signed(-exponent);
        return nearest(format!("{number:.places$}"), number.to_string());
    }
    let scientific = nearest(format!("{number:.places$e}"), shortest);
    let (digits, _) = scientific.split_once('e').unwrap_or((&scientific, ""));
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{digits}e{sign}{:02}", exponent.abs())
}

#[cfg(test)]
mod tests {
    use fastrand::Rng;

    use super::{
        Runes, decimal, decoded, from_base64, length, lower, replace, source_offset, split, trim,
        upper,
    };

    const BROKEN: &[u8] = b"a\xe3\x81-\xff\xc3\xa9";

    #[test]
    fn a_byte_that_is_not_utf_8_counts_as_one_character() {
        assert_eq!(decoded(BROKEN), "a\u{fffd}\u{fffd}-\u{fffd}é");
        assert_eq!(length(BROKEN), 6);
        assert_eq!(length(b"\xf0\x9f\x98\x80\xff"), 2);
        assert_eq!(source_offset(BROKEN, 0), 0);
        assert_eq!(source_offset(BROKEN, 1 + 3 + 3), 3);
        assert_eq!(source_offset(BROKEN, 13), BROKEN.len());
        assert_eq!(lower(b"A\xff"), "a\u{fffd}");
    }

    #[test]
    fn the_length_of_any_bytes_is_the_number_of_their_runes() {
        let mut random = Rng::with_seed(7);
        for _ in 0..2_000 {
            let text: String = (0..random.usize(..40))
                .map(|_| random.choice(["a", "b\n", "é", "日", "\u{1f600}"]).unwrap())
                .collect();
            let bytes = text.as_bytes();
            let (start, end) = bytes.split_at(random.usize(..=bytes.len()));
            for part in [bytes, start, end] {
                assert_eq!(length(part), Runes(part).count(), "{part:?}");
            }
        }
    }

    #[test]
    fn letters_change_one_by_one() {
        assert_eq!(lower("İSΣß".as_bytes()), "isσß");
        assert_eq!(
            upper("ßŉ\u{1f80}\u{1f97}\u{1fb3}\u{1ff3}ǆ".as_bytes()),
            "ßŉ\u{1f88}\u{1f9f}\u{1fbc}\u{1ffc}Ǆ"
        );
    }

    #[test]
    fn trims_every_space_of_unicode() {
        assert_eq!(trim("\u{a0}\u{3000}a b\u{85}\n".as_bytes()), b"a b");
        assert_eq!(trim(b" \t"), b"");
        assert_eq!(trim(b" \xff "), b"\xff");
    }

    #[test]
    fn an_empty_separator_splits_every_character() {
        assert_eq!(split("aé".as_bytes(), b""), [&b"a"[..], "é".as_bytes()]);
        assert_eq!(split(b"", b""), [b""; 0]);
        assert_eq!(split(b"", b","), [b""]);
        assert_eq!(split(b"a,,b", b","), [&b"a"[..], b"", b"b"]);
    }

    #[test]
    fn replaces_the_first_ones() {
        assert_eq!(replace(b"aaa", b"a", b"b", 2), b"bba");
        assert_eq!(replace(b"aaa", b"a", b"b", -1), b"bbb");
        assert_eq!(replace(b"aaa", b"a", b"b", 0), b"aaa");
        assert_eq!(replace("aé".as_bytes(), b"", b"-", -1), "-a-é-".as_bytes());
        assert_eq!(replace("aé".as_bytes(), b"", b"-", 2), "-a-é".as_bytes());
        assert_eq!(replace(b"", b"", b"-", 1), b"-");
    }

    #[test]
    fn base64_may_be_broken_into_lines() {
        assert_eq!(from_base64(b"aGVs\r\nbG8=\n").unwrap(), b"hello");
        assert_eq!(from_base64(b"aGVsbG9=").unwrap(), b"hello");
        assert!(from_base64(b"aGVsbG8").is_err());
        assert!(from_base64(b"aGVs bG8=").is_err());
    }

    #[test]
    fn writes_decimal_numbers_like_go() {
        for (number, expected) in [
            (0.0, "0"),
            (-0.0, "-0"),
            (2.5, "2.5"),
            (100_000.0, "100000"),
            (931_162_662_490_248.3, "9.311626624902482e+14"),
            (1_234_567.0, "1.234567e+06"),
            (1e21, "1e+21"),
            (1.5e-5, "1.5e-05"),
            (1.0 / 16_777_216.0, "5.960464477539063e-08"),
            (65536.0 + 1.0 / 4096.0, "65536.00024414062"),
            (0.5 + 1.0 / 131_072.0, "0.5000076293945312"),
            (123_456.0, "123456"),
            (0.0001, "0.0001"),
            (-1.25e100, "-1.25e+100"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "+Inf"),
            (f64::NEG_INFINITY, "-Inf"),
        ] {
            assert_eq!(decimal(number), expected);
        }
    }
}
