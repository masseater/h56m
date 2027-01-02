use memchr::{memchr, memchr_iter, memrchr};

#[must_use]
pub fn line_start(text: &[u8], at: usize) -> usize {
    memrchr(b'\n', &text[..at]).map_or(0, |n| n + 1)
}

#[must_use]
pub fn line_end(text: &[u8], at: usize) -> usize {
    memchr(b'\n', &text[at..]).map_or(text.len(), |n| at + n)
}

#[must_use]
pub fn lines_before(text: &[u8], at: usize, lines: usize) -> usize {
    let mut start = line_start(text, at);
    for _ in 0..lines {
        if start == 0 {
            break;
        }
        start = line_start(text, start - 1);
    }
    start
}

#[must_use]
pub fn lines_after(text: &[u8], at: usize, lines: usize) -> usize {
    let mut end = line_end(text, at);
    for _ in 0..lines {
        if end == text.len() {
            break;
        }
        end = line_end(text, end + 1);
    }
    end
}

fn units(text: &[u8]) -> usize {
    text.iter()
        .map(|byte| usize::from(byte & 0xc0 != 0x80) + usize::from(*byte >= 0xf0))
        .sum()
}

pub struct Lines<'a> {
    text: &'a [u8],
    breaks: Vec<usize>,
}

impl<'a> Lines<'a> {
    #[must_use]
    pub fn new(text: &'a [u8]) -> Self {
        Self {
            text,
            breaks: memchr_iter(b'\n', text).collect(),
        }
    }

    #[must_use]
    pub fn number(&self, at: usize) -> usize {
        self.breaks.partition_point(|line| *line < at) + 1
    }

    fn start(&self, at: usize) -> usize {
        let before = self.number(at).checked_sub(2);
        before.map_or(0, |line| self.breaks[line] + 1)
    }
}

pub struct Columns<'a> {
    lines: &'a Lines<'a>,
    start: usize,
    end: usize,
    before_start: usize,
    before_end: usize,
}

impl<'a> Columns<'a> {
    #[must_use]
    pub const fn new(lines: &'a Lines<'a>) -> Self {
        Self {
            lines,
            start: 0,
            end: 0,
            before_start: 0,
            before_end: 0,
        }
    }

    pub fn before(&mut self, start: usize, end: usize) -> (usize, usize) {
        let text = self.lines.text;
        if (start, end) != (self.start, self.end) {
            let line = self.lines.start(start);
            self.before_start = if (line..=start).contains(&self.start) {
                self.before_start + units(&text[self.start..start])
            } else {
                units(&text[line..start])
            };
            let line = self.lines.start(end);
            self.before_end = if line <= start {
                self.before_start + units(&text[start..end])
            } else {
                units(&text[line..end])
            };
            (self.start, self.end) = (start, end);
        }
        (self.before_start, self.before_end)
    }
}

#[cfg(test)]
mod tests {
    use super::{Columns, Lines, line_end, line_start, lines_after, lines_before};
    use fastrand::Rng;

    #[test]
    fn counts_the_lines_and_the_utf16_units_before_any_places() {
        let mut random = Rng::with_seed(11);
        for _ in 0..500 {
            let text: String = (0..random.usize(..40))
                .map(|_| random.choice(["a", "\n", "é", "日", "\u{1f600}"]).unwrap())
                .collect();
            let borders: Vec<usize> = (0..=text.len())
                .filter(|at| text.is_char_boundary(*at))
                .collect();
            let lines = Lines::new(text.as_bytes());
            let mut columns = Columns::new(&lines);
            let line_of = |at: usize| text[..at].rsplit('\n').next().unwrap_or_default();
            for _ in 0..12 {
                let first = random.usize(..borders.len());
                let (start, end) = (
                    borders[first],
                    borders[first + random.usize(..borders.len() - first)],
                );
                let expected = [start, end].map(|at| line_of(at).encode_utf16().count());
                assert_eq!(<[usize; 2]>::from(columns.before(start, end)), expected);
                assert_eq!(lines.number(end), text[..end].matches('\n').count() + 1);
            }
        }
    }

    #[test]
    fn reaches_the_edges_of_the_lines_around_a_place() {
        let mut random = Rng::with_seed(7);
        for _ in 0..500 {
            let text: String = (0..random.usize(..20))
                .map(|_| *random.choice(&["a", "bc", "\n"]).unwrap())
                .collect();
            let (bytes, mut end) = (text.as_bytes(), 0);
            let edges = |line: &str| {
                let start = end;
                end += line.len() + 1;
                (start, end - 1)
            };
            let lines: Vec<(usize, usize)> = text.split('\n').map(edges).collect();
            for at in 0..=text.len() {
                let line = text[..at].matches('\n').count();
                assert_eq!((line_start(bytes, at), line_end(bytes, at)), lines[line]);
                for (away, count) in (0..4).zip(0..) {
                    let last = (line + away).min(lines.len() - 1);
                    assert_eq!(
                        lines_before(bytes, at, count),
                        lines[line.saturating_sub(away)].0
                    );
                    assert_eq!(lines_after(bytes, at, count), lines[last].1);
                }
            }
        }
    }
}
