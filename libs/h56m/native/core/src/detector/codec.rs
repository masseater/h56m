#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub start: usize,
    pub end: usize,
}

impl Range {
    const fn overlaps(self, o: Self) -> bool {
        o.start <= self.end && o.end >= self.start
    }

    fn merge(self, o: Self) -> Self {
        Self {
            start: self.start.min(o.start),
            end: self.end.max(o.end),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Segment {
    encoded: Range,
    decoded: Range,
}

const PERCENT: u8 = 1;
const UNICODE: u8 = 2;
const HEX: u8 = 4;
const BASE64: u8 = 8;

const fn precedence(kind: u8) -> u8 {
    match kind {
        PERCENT => 4,
        UNICODE => 3,
        HEX => 2,
        _ => 1,
    }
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

fn hex_value(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

fn unicode_escape(d: &[u8], j: usize) -> Option<usize> {
    let n = d.len();
    if j + 6 < n
        && d[j] == b'\\'
        && d[j + 1] == b'\\'
        && matches!(d[j + 2], b'u' | b'U')
        && d[j + 3..j + 7].iter().all(|c| is_hex(*c))
    {
        return Some(j + 7);
    }
    if j + 5 < n
        && d[j] == b'\\'
        && matches!(d[j + 1], b'u' | b'U')
        && d[j + 2..j + 6].iter().all(|c| is_hex(*c))
    {
        return Some(j + 6);
    }
    None
}

fn code_point_at(d: &[u8], j: usize) -> bool {
    j + 5 < d.len()
        && d[j] == b'U'
        && d[j + 1] == b'+'
        && d[j + 2..j + 6].iter().all(|c| is_hex(*c))
}

fn encoded_run(d: &[u8], start: usize) -> (usize, Option<(u8, Range)>) {
    let n = d.len();
    let mut i = start + 1;
    let mut all_hex = is_hex(d[start]);
    if all_hex {
        while i < n && is_hex(d[i]) {
            i += 1;
        }
    }
    if i < n && is_b64(d[i]) {
        all_hex = false;
        while i < n && is_b64(d[i]) {
            i += 1;
        }
    }
    let run = i - start;
    let mut end = i;
    let mut eq = 0;
    while eq < 2 && end < n && d[end] == b'=' {
        eq += 1;
        end += 1;
    }
    let found = if all_hex && run >= 32 {
        Some((
            HEX,
            Range {
                start,
                end: start + run,
            },
        ))
    } else if run >= 16 && possible_base64_prefix(&d[start..end]) {
        Some((BASE64, Range { start, end }))
    } else {
        None
    };
    (i, found)
}

const BLOCK: usize = 32;
const SHORTEST_RUN: u32 = 16;

fn is_quiet(block: &[u8; BLOCK], run: &mut u32) -> bool {
    let mut marks = 0;
    let mut flags = [0_u8; BLOCK];
    for (flag, byte) in flags.iter_mut().zip(block) {
        let byte = *byte;
        marks |= u8::from(byte == b'%') | u8::from(byte == b'\\') | u8::from(byte == b'+');
        let letter = u8::from((byte | 0x20).wrapping_sub(b'a') < 26);
        let digit = u8::from(byte.wrapping_sub(b'0') < 10);
        let sign = u8::from(byte == b'/') | u8::from(byte == b'-') | u8::from(byte == b'_');
        *flag = 0_u8.wrapping_sub(letter | digit | sign);
    }
    if marks != 0 {
        return false;
    }
    let (words, _) = flags.as_chunks::<8>();
    for word in words {
        let gaps = !u64::from_le_bytes(*word);
        if gaps == 0 {
            *run += 8;
        } else {
            if *run + gaps.trailing_zeros() / 8 >= SHORTEST_RUN {
                return false;
            }
            *run = gaps.leading_zeros() / 8;
        }
        if *run >= SHORTEST_RUN {
            return false;
        }
    }
    true
}

fn skip_quiet(d: &[u8], from: usize) -> usize {
    let mut run = 0;
    let (blocks, _) = d[from..].as_chunks::<BLOCK>();
    let quiet = blocks
        .iter()
        .take_while(|block| is_quiet(block, &mut run))
        .count();
    let mut at = from + quiet * BLOCK;
    while at > from && is_b64(d[at - 1]) {
        at -= 1;
    }
    at
}

fn find_matches(data: &str) -> Vec<(u8, Range)> {
    let d = data.as_bytes();
    let n = d.len();
    let mut all = Vec::new();
    let mut i = 0;
    let mut gate = 0;
    while i < n {
        if i >= gate {
            i = skip_quiet(d, i);
            gate = i + BLOCK + BLOCK / 2;
            if i >= n {
                break;
            }
        }
        let c = d[i];
        if c == b'%' && i + 2 < n && is_hex(d[i + 1]) && is_hex(d[i + 2]) {
            let start = i;
            let mut last = i + 3;
            let mut j = i + 3;
            while j < n && d[j] != b'\n' {
                if d[j] == b'%' && j + 2 < n && is_hex(d[j + 1]) && is_hex(d[j + 2]) {
                    last = j + 3;
                }
                j += 1;
            }
            all.push((PERCENT, Range { start, end: last }));
            i = last;
            continue;
        }
        if c == b'U' && code_point_at(d, i) {
            let after = i + 6;
            if after >= n || is_space(d[after]) {
                let start = i;
                let mut end = after;
                let mut j = after;
                while j < n && is_space(d[j]) {
                    let mut ws = j;
                    while ws < n && is_space(d[ws]) {
                        ws += 1;
                    }
                    if code_point_at(d, ws) && (ws + 6 >= n || is_space(d[ws + 6])) {
                        end = ws + 6;
                        j = end;
                        continue;
                    }
                    break;
                }
                all.push((UNICODE, Range { start, end }));
                i = end;
                continue;
            }
        }
        if c == b'\\' {
            let first = if i + 7 < n
                && d[i + 1] == b'\\'
                && matches!(d[i + 2], b'u' | b'U')
                && d[i + 3..i + 7].iter().all(|c| is_hex(*c))
            {
                Some(i + 7)
            } else if i + 5 < n
                && matches!(d[i + 1], b'u' | b'U')
                && d[i + 2..i + 6].iter().all(|c| is_hex(*c))
            {
                Some(i + 6)
            } else {
                None
            };
            if let Some(mut end) = first {
                while let Some(next) = unicode_escape(d, end) {
                    end = next;
                }
                all.push((UNICODE, Range { start: i, end }));
                i = end;
                continue;
            }
        }
        if is_b64(c) {
            let (next, found) = encoded_run(d, i);
            all.extend(found);
            i = next;
            continue;
        }
        i += 1;
    }
    by_precedence(&all)
}

fn by_precedence(all: &[(u8, Range)]) -> Vec<(u8, Range)> {
    if all.len() <= 1 {
        return all.to_vec();
    }
    let mut filtered = Vec::with_capacity(all.len());
    for (i, m) in all.iter().enumerate() {
        if i > 0 {
            let prev = all[i - 1];
            if m.1.overlaps(prev.1) && precedence(prev.0) > precedence(m.0) {
                continue;
            }
        }
        if let Some(next) = all.get(i + 1)
            && m.1.overlaps(next.1)
            && precedence(next.0) > precedence(m.0)
        {
            continue;
        }
        filtered.push(*m);
    }
    filtered
}

const fn b64_value(c: u8) -> u8 {
    match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' | b'-' => 62,
        b'/' | b'_' => 63,
        _ => 0xff,
    }
}

const fn possible_base64_prefix(v: &[u8]) -> bool {
    if v.len() < 4 {
        return true;
    }
    let (a, b, c, d) = (
        b64_value(v[0]),
        b64_value(v[1]),
        b64_value(v[2]),
        b64_value(v[3]),
    );
    if a | b | c | d == 0xff {
        return true;
    }
    printable(a << 2 | b >> 4) && printable(b << 4 | c >> 2) && printable(c << 6 | d)
}

const fn has_valid_padding(len: usize, padding: usize) -> bool {
    match padding {
        0 => len % 4 != 1,
        1 | 2 => len.is_multiple_of(4),
        _ => false,
    }
}

fn decode_base64(v: &str) -> String {
    let digits = v.trim_end_matches('=').as_bytes();
    let (mut standard, mut url, mut number) = (false, false, false);
    for c in digits {
        standard |= matches!(c, b'+' | b'/');
        url |= matches!(c, b'-' | b'_');
        number |= c.is_ascii_digit();
    }
    if standard && url
        || !(standard || url || number)
        || !has_valid_padding(v.len(), v.len() - digits.len())
    {
        return String::new();
    }
    let mut out = String::with_capacity(digits.len() / 4 * 3 + 2);
    for group in digits.chunks(4) {
        let bits = group
            .iter()
            .fold(0_u32, |bits, c| bits << 6 | u32::from(b64_value(*c)))
            << (6 * (4 - group.len()));
        for byte in &bits.to_be_bytes()[1..group.len()] {
            if !printable(*byte) {
                return String::new();
            }
            out.push(*byte as char);
        }
    }
    out
}

fn decode_hex(v: &str) -> String {
    let b = v.as_bytes();
    if !b.len().is_multiple_of(2) || !b.iter().any(u8::is_ascii_digit) {
        return String::new();
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    for pair in b.chunks(2) {
        let (Some(x), Some(y)) = (hex_value(pair[0]), hex_value(pair[1])) else {
            return String::new();
        };
        let byte = x << 4 | y;
        if !printable(byte) {
            return String::new();
        }
        out.push(byte);
    }
    String::from_utf8(out).unwrap_or_default()
}

fn decode_percent(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(x), Some(y)) = (hex_value(b[i + 1]), hex_value(b[i + 2]))
        {
            let byte = x << 4 | y;
            if !printable(byte) {
                return String::new();
            }
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_default()
}

fn hex4(b: &[u8], at: usize) -> Option<char> {
    let s = std::str::from_utf8(b.get(at..at + 4)?).ok()?;
    Some(char::from_u32(u32::from_str_radix(s, 16).ok()?).unwrap_or('\u{fffd}'))
}

fn decode_unicode(v: &str) -> String {
    let b = v.as_bytes();
    let n = b.len();
    let mut out = String::with_capacity(n);
    let mut i = 0;
    let mut pending: Vec<u8> = Vec::new();
    let flush = |pending: &mut Vec<u8>, out: &mut String| {
        out.push_str(&String::from_utf8_lossy(pending));
        pending.clear();
    };
    if v.contains("U+") {
        while i < n {
            if i + 5 < n
                && b[i] == b'U'
                && b[i + 1] == b'+'
                && let Some(r) = hex4(b, i + 2)
            {
                flush(&mut pending, &mut out);
                out.push(r);
                i += 6;
                if i < n
                    && (b[i] == b' ' || b[i] == b'\t')
                    && i + 6 < n
                    && b[i + 1] == b'U'
                    && b[i + 2] == b'+'
                {
                    i += 1;
                }
                continue;
            }
            pending.push(b[i]);
            i += 1;
        }
    } else if v.contains("\\u") || v.contains("\\U") {
        while i < n {
            if b[i] == b'\\' {
                if i + 6 < n
                    && b[i + 1] == b'\\'
                    && matches!(b[i + 2], b'u' | b'U')
                    && let Some(r) = hex4(b, i + 3)
                {
                    flush(&mut pending, &mut out);
                    out.push(r);
                    i += 7;
                    continue;
                }
                if i + 5 < n
                    && matches!(b[i + 1], b'u' | b'U')
                    && let Some(r) = hex4(b, i + 2)
                {
                    flush(&mut pending, &mut out);
                    out.push(r);
                    i += 6;
                    continue;
                }
            }
            pending.push(b[i]);
            i += 1;
        }
    } else {
        return v.to_owned();
    }
    flush(&mut pending, &mut out);
    out
}

fn decode_one(kind: u8, v: &str) -> String {
    match kind {
        PERCENT => decode_percent(v),
        UNICODE => decode_unicode(v),
        HEX => decode_hex(v),
        _ => decode_base64(v),
    }
}

pub fn decode(data: &str, out: &mut String) -> Vec<Segment> {
    out.clear();
    let mut segments = Vec::new();
    let mut at = 0;
    for (kind, range) in find_matches(data) {
        let value = decode_one(kind, &data[range.start..range.end]);
        if value.is_empty() {
            continue;
        }
        out.push_str(&data[at..range.start]);
        let start = out.len();
        out.push_str(&value);
        segments.push(Segment {
            encoded: range,
            decoded: Range {
                start,
                end: out.len(),
            },
        });
        at = range.end;
    }
    if !segments.is_empty() {
        out.push_str(&data[at..]);
    }
    segments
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

pub fn overlapping(segments: &[Segment], range: Range) -> Option<Range> {
    let first = segments.partition_point(|s| s.decoded.end < range.start);
    let count = segments[first..].partition_point(|s| s.decoded.start <= range.end);
    let last = (first + count).checked_sub(1).filter(|_| count > 0)?;
    Some(segments[first].decoded.merge(segments[last].decoded))
}

pub fn to_original(levels: &[Vec<Segment>], decoded: Range) -> (Range, bool) {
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

pub fn current_line(near: Range, current: &str) -> &str {
    let bytes = current.as_bytes();
    let from = near.start.min(bytes.len().saturating_sub(1));
    let start = memchr::memrchr(b'\n', &bytes[..(from + 1).min(bytes.len())]).unwrap_or(0);
    let end = memchr::memchr(b'\n', &bytes[near.end..]).map_or(bytes.len(), |i| near.end + i);
    &current[start..end]
}

#[cfg(test)]
mod tests {
    use super::{Range, decode, to_original};

    const SECRET: &str = concat!("sk", "_live_", "abcdefghijklmnop");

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
            let mut decoded = String::new();
            let segments = decode(&format!("k: {encoded}\n"), &mut decoded);
            assert_eq!(decoded, format!("k: {SECRET}\n"), "{encoded}");
            assert_eq!(segments.len(), 1);
        }
    }

    #[test]
    fn maps_a_nested_match_back_to_the_original_bytes() {
        let inner = base64_of(&format!("x={SECRET}"));
        let outer = base64_of(&inner);
        let text = format!("v: {outer}\n");
        let (mut once, mut twice) = (String::new(), String::new());
        let levels = [decode(&text, &mut once), decode(&once, &mut twice)];
        let start = twice.find(SECRET).unwrap();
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
        assert!(decode("plain words only\n", &mut String::new()).is_empty());
    }

    fn base64_of(text: &str) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(text)
    }
}
