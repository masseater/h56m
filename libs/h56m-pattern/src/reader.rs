use regex_syntax::hir::{Capture, Class, ClassUnicode, ClassUnicodeRange, Hir, Look, Repetition};

use crate::go::{Letters, SPACES, count, letters, named};

const KELVIN: char = '\u{212a}';
const LONG_S: char = '\u{17f}';
pub const FOLDED: [char; 2] = [LONG_S, KELVIN];
const DEEPEST: usize = 40;

type Ranges = Vec<ClassUnicodeRange>;

#[derive(Clone, Copy, Default)]
struct Mode {
    fold: bool,
    lines: bool,
    dot_newline: bool,
}

enum Atom {
    Letter(char),
    Part(Hir),
    Flags,
}

enum Member {
    Letter(char),
    Set(Letters, bool),
}

struct Reader<'a> {
    rest: &'a str,
    names: Vec<&'a str>,
    groups: u32,
    depth: usize,
}

pub fn read(source: &str) -> Option<Hir> {
    let mut reader = Reader {
        rest: source,
        names: Vec::new(),
        groups: 0,
        depth: 0,
    };
    let hir = reader.branches(Mode::default())?;
    reader.rest.is_empty().then_some(hir)
}

fn is_plain(name: &str) -> bool {
    name.starts_with(|letter: char| letter.is_ascii_alphabetic() || letter == '_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn with_flags(flags: &str, mut mode: Mode) -> Option<Mode> {
    let (on, off) = match flags.split_once('-') {
        Some((_, "")) => return None,
        Some(parts) => parts,
        None => (flags, ""),
    };
    for (letters, value) in [(on, true), (off, false)] {
        for letter in letters.chars() {
            let flag = match letter {
                _ if flags.matches(letter).count() > 1 => return None,
                'i' => &mut mode.fold,
                'm' => &mut mode.lines,
                's' => &mut mode.dot_newline,
                _ => return None,
            };
            *flag = value;
        }
    }
    Some(mode)
}

fn fold(ranges: &mut Ranges) {
    for at in 0..ranges.len() {
        let (start, end) = (ranges[at].start(), ranges[at].end());
        for (low, high, shift) in [(b'a', b'z', b'A'), (b'A', b'Z', b'a')] {
            let from = start.max(low as char);
            let to = end.min(high as char);
            if from <= to {
                let moved = |letter: char| (letter as u8 - low + shift) as char;
                ranges.push(ClassUnicodeRange::new(moved(from), moved(to)));
            }
        }
        let has = |letter: char| start <= letter && letter <= end;
        if has('k') || has('K') {
            ranges.push(ClassUnicodeRange::new(KELVIN, KELVIN));
        }
        if has('s') || has('S') {
            ranges.push(ClassUnicodeRange::new(LONG_S, LONG_S));
        }
    }
}

fn set(mut ranges: Ranges, folded: bool, negated: bool) -> ClassUnicode {
    if folded {
        fold(&mut ranges);
    }
    let mut set = ClassUnicode::new(ranges);
    if negated {
        set.negate();
    }
    set
}

fn ranges(letters: Letters) -> impl Iterator<Item = ClassUnicodeRange> {
    letters
        .iter()
        .map(|(from, to)| ClassUnicodeRange::new(*from, *to))
}

fn extend(out: &mut Ranges, letters: Letters, folded: bool, negated: bool) {
    if negated {
        out.extend(set(ranges(letters).collect(), folded, true).ranges());
    } else {
        out.extend(ranges(letters));
    }
}

fn class(ranges: Ranges, folded: bool, negated: bool) -> Hir {
    Hir::class(Class::Unicode(set(ranges, folded, negated)))
}

fn literal(letter: char, mode: Mode) -> Option<Atom> {
    if !mode.fold {
        return Some(Atom::Letter(letter));
    }
    if !letter.is_ascii() {
        return None;
    }
    Some(if letter.is_ascii_alphabetic() {
        let range = ClassUnicodeRange::new(letter, letter);
        Atom::Part(class(vec![range], true, false))
    } else {
        Atom::Letter(letter)
    })
}

impl<'a> Reader<'a> {
    fn take(&mut self, prefix: char) -> bool {
        let after = self.rest.strip_prefix(prefix);
        self.rest = after.unwrap_or(self.rest);
        after.is_some()
    }

    fn letter(&mut self) -> Option<char> {
        let mut letters = self.rest.chars();
        let letter = letters.next();
        self.rest = letters.as_str();
        letter
    }

    fn branches(&mut self, mut mode: Mode) -> Option<Hir> {
        let mut branches = vec![self.sequence(&mut mode)?];
        while self.take('|') {
            branches.push(self.sequence(&mut mode)?);
        }
        Some(Hir::alternation(branches))
    }

    fn sequence(&mut self, mode: &mut Mode) -> Option<Hir> {
        let mut parts = Vec::new();
        let mut run = Vec::new();
        while !self.rest.is_empty() && !self.rest.starts_with(['|', ')']) {
            let part = match self.atom(mode)? {
                Atom::Flags => continue,
                Atom::Letter(letter) if !self.repeats() => {
                    run.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
                    continue;
                }
                Atom::Letter(letter) => {
                    Hir::literal(letter.encode_utf8(&mut [0; 4]).as_bytes().to_vec())
                }
                Atom::Part(part) => part,
            };
            if !run.is_empty() {
                parts.push(Hir::literal(std::mem::take(&mut run)));
            }
            parts.push(if self.repeats() {
                self.repeated(part)?
            } else {
                part
            });
        }
        parts.push(Hir::literal(run));
        Some(Hir::concat(parts))
    }

    fn repeats(&self) -> bool {
        self.rest.starts_with(['*', '+', '?'])
            || self.rest.strip_prefix('{').and_then(count).is_some()
    }

    fn repeated(&mut self, sub: Hir) -> Option<Hir> {
        let after = self.rest.get(1..)?;
        let (min, max, after) = match self.rest.as_bytes()[0] {
            b'*' => (0, None, after),
            b'+' => (1, None, after),
            b'?' => (0, Some(1), after),
            _ => {
                let (min, max, after) = count(after)?;
                let max = max.map(str::parse).transpose().ok()?;
                (min.parse().ok()?, max, after)
            }
        };
        self.rest = after;
        let greedy = !self.take('?');
        let known = max.is_none_or(|max| min <= max) && !self.repeats();
        known.then(|| {
            Hir::repetition(Repetition {
                min,
                max,
                greedy,
                sub: Box::new(sub),
            })
        })
    }

    fn atom(&mut self, mode: &mut Mode) -> Option<Atom> {
        if self.repeats() {
            return None;
        }
        Some(Atom::Part(match self.letter()? {
            '(' => return self.group(mode),
            '[' => self.class(mode.fold)?,
            '\\' => return self.escape(*mode),
            '.' if mode.dot_newline => class(Vec::new(), false, true),
            '.' => class(vec![ClassUnicodeRange::new('\n', '\n')], false, true),
            '^' if mode.lines => Hir::look(Look::StartLF),
            '^' => Hir::look(Look::Start),
            '$' if mode.lines => Hir::look(Look::EndLF),
            '$' => Hir::look(Look::End),
            letter => return literal(letter, *mode),
        }))
    }

    fn escape(&mut self, mode: Mode) -> Option<Atom> {
        let look = match self.rest.as_bytes().first()? {
            b'b' => Look::WordAscii,
            b'B' => Look::WordAsciiNegate,
            b'A' => Look::Start,
            b'z' => Look::End,
            _ => {
                return match self.escaped()? {
                    Member::Letter(letter) => literal(letter, mode),
                    Member::Set(letters, negated) => {
                        let ranges = ranges(letters).collect();
                        Some(Atom::Part(class(ranges, mode.fold, negated)))
                    }
                };
            }
        };
        self.letter();
        Some(Atom::Part(Hir::look(look)))
    }

    fn escaped(&mut self) -> Option<Member> {
        Some(Member::Letter(match self.letter()? {
            'a' => '\x07',
            'f' => '\x0c',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'v' => '\x0b',
            'x' => self.code()?,
            letter @ ('d' | 'D') => return Some(Member::Set(letters("digit")?, letter == 'D')),
            letter @ ('w' | 'W') => return Some(Member::Set(letters("word")?, letter == 'W')),
            letter @ ('s' | 'S') => return Some(Member::Set(SPACES, letter == 'S')),
            letter if letter.is_ascii() && !letter.is_ascii_alphanumeric() => letter,
            _ => return None,
        }))
    }

    fn code(&mut self) -> Option<char> {
        let (digits, after) = match self.rest.strip_prefix('{') {
            Some(inner) => inner.split_once('}')?,
            None => self.rest.split_at_checked(2)?,
        };
        self.rest = after;
        let hex = digits.bytes().all(|b| b.is_ascii_hexdigit());
        let code = u32::from_str_radix(digits, 16).ok().filter(|_| hex)?;
        char::from_u32(code)
    }

    fn member(&mut self) -> Option<Member> {
        if self.take('\\') {
            self.escaped()
        } else {
            self.letter().map(Member::Letter)
        }
    }

    fn class(&mut self, folded: bool) -> Option<Hir> {
        let negated = self.take('^');
        let mut ranges = Vec::new();
        let first = self.rest.len();
        while !self.rest.starts_with(']') || self.rest.len() == first {
            if let Some(found) = named(self.rest).ok()? {
                let name = &found[2..found.len() - 2];
                let plain = name.strip_prefix('^');
                let letters = letters(plain.unwrap_or(name))?;
                extend(&mut ranges, letters, folded, plain.is_some());
                self.rest = &self.rest[found.len()..];
                continue;
            }
            match self.member()? {
                Member::Letter(low) => ranges.push(self.range(low, folded)?),
                Member::Set(letters, negated) => extend(&mut ranges, letters, folded, negated),
            }
        }
        self.letter();
        Some(class(ranges, folded, negated))
    }

    fn range(&mut self, low: char, folded: bool) -> Option<ClassUnicodeRange> {
        let after = self.rest.strip_prefix('-');
        let high = match after.filter(|after| !after.starts_with(']')) {
            Some(after) => {
                self.rest = after;
                match self.member()? {
                    Member::Letter(high) => high,
                    Member::Set(..) => return None,
                }
            }
            None => low,
        };
        (low <= high && (high.is_ascii() || !folded)).then(|| ClassUnicodeRange::new(low, high))
    }

    fn group(&mut self, mode: &mut Mode) -> Option<Atom> {
        let Some(head) = self.rest.strip_prefix('?') else {
            return self.capture(None, *mode);
        };
        if let Some(named) = head.strip_prefix("P<").or_else(|| head.strip_prefix('<')) {
            let (name, after) = named.split_once('>')?;
            if !is_plain(name) || self.names.contains(&name) {
                return None;
            }
            self.names.push(name);
            self.rest = after;
            return self.capture(Some(name), *mode);
        }
        let end = head.find([':', ')'])?;
        let (flags, after) = head.split_at(end);
        let inner = with_flags(flags, *mode)?;
        self.rest = after;
        if self.take(':') {
            return self.inside(inner).map(Atom::Part);
        }
        *mode = inner;
        (self.take(')') && !flags.is_empty()).then_some(Atom::Flags)
    }

    fn capture(&mut self, name: Option<&'a str>, mode: Mode) -> Option<Atom> {
        self.groups += 1;
        let index = self.groups;
        Some(Atom::Part(Hir::capture(Capture {
            index,
            name: name.map(Into::into),
            sub: Box::new(self.inside(mode)?),
        })))
    }

    fn inside(&mut self, mode: Mode) -> Option<Hir> {
        if self.depth == DEEPEST {
            return None;
        }
        self.depth += 1;
        let hir = self.branches(mode)?;
        self.depth -= 1;
        self.take(')').then_some(hir)
    }
}
