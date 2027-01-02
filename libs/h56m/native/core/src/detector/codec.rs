use std::range::Range;

use h56m_text::line_end;

#[derive(Debug, Clone, Copy)]
pub struct Segment {
    encoded: Range<usize>,
    decoded: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Base64,
    Hex,
    Unicode,
    Percent,
}

type Found = (Kind, Range<usize>);

const BLOCK: usize = 32;
const SHORTEST_RUN: usize = 16;
const SHORTEST_HEX: usize = 32;

const fn touches(one: Range<usize>, other: Range<usize>) -> bool {
    other.start <= one.end && other.end >= one.start
}

const fn is_hex(c: u8) -> bool {
    c.is_ascii_hexdigit()
}

const fn is_b64(c: u8) -> bool {
    (c | 0x20).wrapping_sub(b'a') < 26
        || c.wrapping_sub(b'0') < 10
        || matches!(c, b'_' | b'/' | b'+' | b'-')
}

const fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c | 0x0b)
}

const fn printable(b: u8) -> bool {
    b > 0x08 && b < 0x7f
}

fn hex_value(c: u8) -> u8 {
    let digit = char::from(c).to_digit(16);
    digit
        .and_then(|digit| u8::try_from(digit).ok())
        .unwrap_or(0)
}

fn hex_digits(d: &[u8], at: usize, count: usize) -> bool {
    d.get(at..at + count)
        .is_some_and(|digits| digits.iter().all(|c| is_hex(*c)))
}

fn percent_at(d: &[u8], at: usize) -> bool {
    d[at] == b'%' && hex_digits(d, at + 1, 2)
}

fn code_point_at(d: &[u8], at: usize) -> bool {
    d[at..].starts_with(b"U+")
        && hex_digits(d, at + 2, 4)
        && d.get(at + 6).is_none_or(|c| is_space(*c))
}

fn escape_at(d: &[u8], at: usize) -> Option<usize> {
    let slashes = d[at..].iter().take(2).take_while(|c| **c == b'\\').count();
    let end = at + slashes + 5;
    (slashes > 0 && matches!(d.get(at + slashes), Some(b'u' | b'U')) && hex_digits(d, end - 4, 4))
        .then_some(end)
}

fn percents(d: &[u8], start: usize) -> usize {
    let line = line_end(d, start);
    memchr::memrchr_iter(b'%', &d[start..line])
        .find(|at| percent_at(d, start + at))
        .map_or(start, |at| start + at + 3)
}

fn code_points(d: &[u8], start: usize) -> usize {
    let mut end = start + 6;
    loop {
        let spaces = d[end..].iter().take_while(|c| is_space(**c)).count();
        let next = end + spaces;
        if spaces == 0 || !code_point_at(d, next) {
            return end;
        }
        end = next + 6;
    }
}

fn escapes(d: &[u8], first: usize) -> usize {
    std::iter::successors(Some(first), |end| escape_at(d, *end))
        .last()
        .unwrap_or(first)
}

fn bits(flags: &[u8; BLOCK]) -> u64 {
    flags.as_chunks::<8>().0.iter().rev().fold(0, |bits, word| {
        bits << 8 | (u64::from_le_bytes(*word).wrapping_mul(0x0102_0408_1020_4080) >> 56)
    })
}

fn block_bits(block: &[u8; BLOCK + 1]) -> (u64, u64) {
    let mut runs = [0; BLOCK];
    let mut marks = [0; BLOCK];
    for at in 0..BLOCK {
        let (byte, next) = (block[at], block[at + 1]);
        runs[at] = u8::from((byte | 0x20).wrapping_sub(b'a') < 26)
            | u8::from(byte.wrapping_sub(b'0') < 10)
            | u8::from(byte == b'/')
            | u8::from(byte == b'-')
            | u8::from(byte == b'+')
            | u8::from(byte == b'_');
        marks[at] = u8::from(byte == b'%')
            | (u8::from(byte == b'\\') & u8::from(next | 0x20 == b'u'))
            | (u8::from(byte == b'U') & u8::from(next == b'+'));
    }
    let marks = if marks == [0; BLOCK] { 0 } else { bits(&marks) };
    (bits(&runs), marks)
}

fn each_start(d: &[u8], mut found: impl FnMut(usize)) {
    let mut tail = [0; BLOCK + 1];
    let (mut runs, mut marks) = (0, 0);
    for at in (0..d.len() + BLOCK - 1).step_by(BLOCK) {
        let rest = d.get(at..).unwrap_or_default();
        let block = rest.first_chunk().unwrap_or_else(|| {
            tail = [0; BLOCK + 1];
            tail[..rest.len()].copy_from_slice(rest);
            &tail
        });
        let (new_runs, new_marks) = block_bits(block);
        runs = runs >> BLOCK | new_runs << BLOCK;
        marks = marks >> BLOCK | new_marks << BLOCK;
        let pairs = runs & runs >> 1;
        let fours = pairs & pairs >> 2;
        let eights = fours & fours >> 4;
        let long = eights & eights >> 8 & !(runs << 1);
        let mut starts = (long | marks) & 0x1_ffff_fffe;
        while starts != 0 {
            found(at + starts.trailing_zeros() as usize - BLOCK);
            starts &= starts - 1;
        }
    }
}

fn marked(d: &[u8], at: usize, from: usize) -> Option<Found> {
    let (kind, start, end) = match d[at] {
        b'%' if percent_at(d, at) => (Kind::Percent, at, percents(d, at)),
        b'U' if code_point_at(d, at) => (Kind::Unicode, at, code_points(d, at)),
        b'\\' => {
            let doubled = at > from && d[at - 1] == b'\\' && at + 6 < d.len();
            let start = at - usize::from(doubled);
            (Kind::Unicode, start, escapes(d, escape_at(d, start)?))
        }
        _ => return None,
    };
    Some((kind, Range { start, end }))
}

fn encoded_run(d: &[u8], start: usize) -> Option<Found> {
    let run = &d[start..];
    let first = run.first_chunk::<SHORTEST_RUN>()?;
    let count = |is: fn(u8) -> bool| run.iter().take_while(|c| is(**c)).count();
    let digits = count(is_hex);
    if digits >= SHORTEST_HEX && !run.get(digits).is_some_and(|c| is_b64(*c)) {
        let end = start + digits;
        return Some((Kind::Hex, Range { start, end }));
    }
    if !group(&first[..4]).iter().all(|c| printable(*c)) {
        return None;
    }
    let digits = count(is_b64);
    let padding = run[digits..]
        .iter()
        .take(2)
        .take_while(|c| **c == b'=')
        .count();
    let end = start + digits + padding;
    (digits >= SHORTEST_RUN).then_some((Kind::Base64, Range { start, end }))
}

fn find_matches(d: &[u8]) -> Vec<Found> {
    let mut all = Vec::new();
    let mut from = 0;
    each_start(d, |at| {
        if at < from || d[at] == b'U' && at > from && is_b64(d[at - 1]) {
            return;
        }
        let Some(found) = marked(d, at, from) else {
            all.extend(encoded_run(d, at));
            return;
        };
        all.push(found);
        from = found.1.end;
        if !d[from..].starts_with(b"U+") {
            all.extend(encoded_run(d, from));
        }
    });
    all
}

fn outranked(all: &[Found], index: usize) -> bool {
    let (kind, range) = all[index];
    let near = &all[index.saturating_sub(1)..(index + 2).min(all.len())];
    near.iter()
        .any(|(other, at)| *other > kind && touches(range, *at))
}

const fn b64_value(c: u8) -> u8 {
    match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' | b'-' => 62,
        _ => 63,
    }
}

fn group(digits: &[u8]) -> [u8; 3] {
    let bits = digits
        .iter()
        .fold(0_u32, |bits, c| bits << 6 | u32::from(b64_value(*c)));
    let [_, bytes @ ..] = (bits << (6 * (4 - digits.len()))).to_be_bytes();
    bytes
}

const fn has_valid_padding(len: usize, padding: usize) -> bool {
    match padding {
        0 => len % 4 != 1,
        1 | 2 => len.is_multiple_of(4),
        _ => false,
    }
}

fn push_printable(byte: u8, out: &mut Vec<u8>) -> bool {
    out.push(byte);
    printable(byte)
}

fn decode_base64(v: &[u8], out: &mut Vec<u8>) -> bool {
    let padding = v.iter().rev().take_while(|c| **c == b'=').count();
    let digits = &v[..v.len() - padding];
    let (mut standard, mut url, mut number) = (false, false, false);
    for c in digits {
        standard |= matches!(c, b'+' | b'/');
        url |= matches!(c, b'-' | b'_');
        number |= c.is_ascii_digit();
    }
    !(standard && url)
        && (standard || url || number)
        && has_valid_padding(v.len(), padding)
        && digits.chunks(4).all(|chunk| {
            group(chunk)[..chunk.len() - 1]
                .iter()
                .all(|byte| push_printable(*byte, out))
        })
}

fn decode_hex(v: &[u8], out: &mut Vec<u8>) -> bool {
    let (pairs, rest) = v.as_chunks::<2>();
    rest.is_empty()
        && v.iter().any(u8::is_ascii_digit)
        && pairs
            .iter()
            .all(|[x, y]| push_printable(hex_value(*x) << 4 | hex_value(*y), out))
}

fn decode_percent(d: &[u8], out: &mut Vec<u8>) -> bool {
    let mut at = 0;
    for percent in memchr::memchr_iter(b'%', d) {
        if percent_at(d, percent) {
            out.extend_from_slice(&d[at..percent]);
            let byte = hex_value(d[percent + 1]) << 4 | hex_value(d[percent + 2]);
            if !push_printable(byte, out) {
                return false;
            }
            at = percent + 3;
        }
    }
    out.extend_from_slice(&d[at..]);
    true
}

fn decode_unicode(d: &[u8], out: &mut Vec<u8>) -> bool {
    let mut at = 0;
    while at < d.len() {
        let end = if code_point_at(d, at) {
            Some(at + 6)
        } else {
            escape_at(d, at)
        };
        let Some(end) = end else {
            out.push(d[at]);
            at += 1;
            continue;
        };
        let scalar = d[end - 4..end]
            .iter()
            .fold(0, |scalar, c| scalar << 4 | u32::from(hex_value(*c)));
        let letter = char::from_u32(scalar).unwrap_or(char::REPLACEMENT_CHARACTER);
        out.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
        at = end + usize::from(matches!(d[end..], [b' ' | b'\t', b'U', ..]));
    }
    true
}

fn decode_one(kind: Kind, v: &[u8], out: &mut Vec<u8>) -> bool {
    match kind {
        Kind::Percent => decode_percent(v, out),
        Kind::Unicode => decode_unicode(v, out),
        Kind::Hex => decode_hex(v, out),
        Kind::Base64 => decode_base64(v, out),
    }
}

pub fn decode(data: &[u8]) -> (Vec<u8>, Vec<Segment>) {
    let mut out = Vec::new();
    let all = find_matches(data);
    let mut segments = Vec::new();
    let mut value = Vec::new();
    let mut at = 0;
    for (index, (kind, range)) in all.iter().enumerate() {
        value.clear();
        if outranked(&all, index) || !decode_one(*kind, &data[*range], &mut value) {
            continue;
        }
        if segments.is_empty() {
            out.reserve(data.len());
        }
        out.extend_from_slice(&data[at..range.start]);
        let start = out.len();
        out.extend_from_slice(&value);
        segments.push(Segment {
            encoded: *range,
            decoded: Range {
                start,
                end: out.len(),
            },
        });
        at = range.end;
    }
    if !segments.is_empty() {
        out.extend_from_slice(&data[at..]);
    }
    (out, segments)
}

fn encoded_offset(segments: &[Segment], offset: usize, round_up: bool) -> usize {
    let after = segments.partition_point(|s| s.decoded.start < offset);
    let Some(previous) = after.checked_sub(1).map(|i| &segments[i]) else {
        return offset;
    };
    if offset >= previous.decoded.end {
        previous.encoded.end + (offset - previous.decoded.end)
    } else if round_up {
        previous.encoded.end
    } else {
        previous.encoded.start
    }
}

pub fn overlapping(segments: &[Segment], range: Range<usize>) -> Option<Range<usize>> {
    let first = segments.partition_point(|s| s.decoded.end < range.start);
    let count = segments[first..].partition_point(|s| s.decoded.start <= range.end);
    let last = (first + count).checked_sub(1).filter(|_| count > 0)?;
    Some(Range {
        start: segments[first].decoded.start,
        end: segments[last].decoded.end,
    })
}

pub fn to_original(levels: &[Vec<Segment>], decoded: Range<usize>) -> (Range<usize>, bool) {
    let mut range = decoded;
    let mut encoded = false;
    for segments in levels.iter().rev() {
        encoded |= overlapping(segments, range).is_some();
        range = Range {
            start: encoded_offset(segments, range.start, false),
            end: encoded_offset(segments, range.end, range.end > range.start),
        };
    }
    (range, encoded)
}

pub fn current_line(near: Range<usize>, bytes: &[u8]) -> &[u8] {
    let from = near.start.min(bytes.len().saturating_sub(1));
    let start = memchr::memrchr(b'\n', &bytes[..(from + 1).min(bytes.len())]).unwrap_or(0);
    &bytes[start..line_end(bytes, near.end)]
}

#[cfg(test)]
mod tests {
    use super::{Range, decode, each_start, is_b64, to_original, touches};
    use fastrand::Rng;

    const SECRET: &str = concat!("sk", "_live_", "abcdefghijklmnop");

    fn read(text: &[u8]) -> &str {
        std::str::from_utf8(text).unwrap()
    }

    fn hex(text: &str) -> String {
        text.bytes()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .concat()
    }

    #[test]
    fn decodes_each_encoding_once_per_pass() {
        let percent: String = SECRET
            .bytes()
            .map(|b| format!("%{b:02X}"))
            .collect::<Vec<_>>()
            .concat();
        let unicode: String = SECRET
            .chars()
            .map(|c| format!("\\u{:04x}", c as u32))
            .collect::<Vec<_>>()
            .concat();
        for encoded in [hex(SECRET), percent, unicode] {
            let (decoded, segments) = decode(format!("k: {encoded}\n").as_bytes());
            assert_eq!(read(&decoded), format!("k: {SECRET}\n"), "{encoded}");
            assert_eq!(segments.len(), 1);
        }
    }

    #[test]
    fn maps_a_nested_match_back_to_the_original_bytes() {
        let inner = base64_of(&format!("x={SECRET}"));
        let outer = base64_of(&inner);
        let text = format!("v: {outer}\n");
        let (once, first) = decode(text.as_bytes());
        let (twice, second) = decode(&once);
        let levels = [first, second];
        let start = read(&twice).find(SECRET).unwrap();
        let (original, encoded) = to_original(
            &levels,
            Range {
                start,
                end: start + SECRET.len(),
            },
        );
        assert!(encoded);
        assert_eq!(
            original,
            Range {
                start: 3,
                end: 3 + outer.len()
            }
        );
    }

    #[test]
    fn leaves_text_without_encodings_alone() {
        assert!(decode(b"plain words only\n").1.is_empty());
    }

    #[test]
    fn reads_escapes_where_one_ends_and_the_next_begins() {
        for (text, decoded) in [
            (r"\\u0041.", "A."),
            (r"\\u0041", r"\A"),
            (r"\u0041\\u0042", "AB"),
            ("U+0041 U+0042\tU+0043", "ABC"),
            ("U+0041  U+0042\nU+0043\n", "A  B\nC\n"),
            ("%41U+0042", "AU+0042"),
            (r"\u0041U+0042", "AB"),
            ("%41 %4 %42", "A %4 B"),
            (r"\ud800", "\u{fffd}"),
        ] {
            assert_eq!(read(&decode(text.as_bytes()).0), decoded, "{text}");
        }
        for text in [r"\u+041", "U++041", "xU+0041", "U+0041x", "%+1"] {
            assert!(decode(text.as_bytes()).1.is_empty(), "{text}");
        }
    }

    #[test]
    fn finds_the_starts_that_a_plain_reading_finds() {
        const PIECES: [&str; 12] = [
            "%",
            "\\",
            "\\u",
            "U+",
            "+",
            "a",
            "0",
            "-",
            "=",
            "\n",
            "é",
            "abcdefghijklmno",
        ];
        let mut random = Rng::with_seed(7);
        for _ in 0..2_000 {
            let text = (0..random.usize(..40))
                .map(|_| random.choice(PIECES).unwrap())
                .collect::<String>();
            let bytes = text.as_bytes();
            let mut found = Vec::new();
            each_start(bytes, |at| found.push(at));
            let plain = (0..bytes.len())
                .filter(|at| starts_at(bytes, *at))
                .collect::<Vec<_>>();
            assert_eq!(found, plain, "{text:?}");
        }
    }

    #[test]
    fn ranges_that_touch_overlap() {
        let middle = Range::from(3..5);
        for (start, end, is_touching) in [
            (0, 2, false),
            (0, 3, true),
            (4, 4, true),
            (5, 9, true),
            (6, 9, false),
        ] {
            let other = Range { start, end };
            assert_eq!(touches(middle, other), is_touching, "{other:?}");
            assert_eq!(touches(other, middle), is_touching, "{other:?}");
        }
    }

    fn starts_at(bytes: &[u8], at: usize) -> bool {
        let rest = &bytes[at..];
        let begins = at == 0 || !is_b64(bytes[at - 1]);
        let long = rest
            .first_chunk::<16>()
            .is_some_and(|run| run.iter().all(|c| is_b64(*c)));
        begins && long
            || ["%", r"\u", r"\U", "U+"]
                .iter()
                .any(|mark| rest.starts_with(mark.as_bytes()))
    }

    fn base64_of(text: &str) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(text)
    }
}
