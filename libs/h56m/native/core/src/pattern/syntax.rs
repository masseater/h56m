use anyhow::{Result, anyhow};
use regex_syntax::ast::{
    AssertionKind, Ast, ClassAsciiKind, ClassSet, ClassSetItem, Flag, Flags, FlagsItemKind,
    GroupKind, RepetitionKind, RepetitionRange, Visitor, parse::Parser, visit,
};
use regex_syntax::hir::{
    Capture, Class, ClassBytes, ClassBytesRange, ClassUnicode, ClassUnicodeRange, Hir, HirKind,
    Look, Repetition, translate::Translator,
};

const KELVIN: char = '\u{212a}';
const LONG_S: char = '\u{17f}';

#[derive(Clone, Copy)]
struct Mode {
    fold: bool,
    dot_newline: bool,
    unicode: bool,
    start: Look,
    end: Look,
}

struct Unsupported;

struct NeedsTables;

impl Visitor for NeedsTables {
    type Output = ();
    type Err = Self;

    fn finish(self) -> Result<(), Self> {
        Ok(())
    }

    fn visit_pre(&mut self, ast: &Ast) -> Result<(), Self> {
        let bytes = |flags: &Flags| flags.flag_state(Flag::Unicode) == Some(false);
        let needs = match ast {
            Ast::ClassUnicode(_) => true,
            Ast::Flags(set) => bytes(&set.flags),
            Ast::Group(group) => {
                group.flags().is_some_and(bytes) && !matches!(*group.ast, Ast::Assertion(_))
            }
            _ => false,
        };
        if needs { Err(Self) } else { Ok(()) }
    }

    fn visit_class_set_item_pre(&mut self, item: &ClassSetItem) -> Result<(), Self> {
        if matches!(item, ClassSetItem::Unicode(_)) {
            Err(Self)
        } else {
            Ok(())
        }
    }
}

pub fn check(pattern: &str) -> Result<()> {
    let ast = Parser::new()
        .parse(pattern)
        .map_err(|error| anyhow!("{error}"))?;
    visit(&ast, NeedsTables).or_else(|NeedsTables| {
        Translator::new()
            .translate(pattern, &ast)
            .map(|_| ())
            .map_err(|error| anyhow!("{error}"))
    })
}

pub fn parse(pattern: &str) -> Result<Hir> {
    let ast = Parser::new()
        .parse(pattern)
        .map_err(|error| anyhow!("{error}"))?;
    let mut mode = Mode {
        fold: false,
        dot_newline: false,
        unicode: true,
        start: Look::Start,
        end: Look::End,
    };
    translate(&ast, &mut mode).or_else(|Unsupported| {
        Translator::new()
            .translate(pattern, &ast)
            .map_err(|error| anyhow!("{error}"))
    })
}

pub fn compact(hir: &Hir) -> Hir {
    if hir.properties().look_set().contains(Look::WordAsciiNegate) {
        hir.clone()
    } else {
        shorten(hir)
    }
}

fn apply(flags: &Flags, mode: &mut Mode) -> Result<(), Unsupported> {
    let mut on = true;
    for item in &flags.items {
        match item.kind {
            FlagsItemKind::Negation => on = false,
            FlagsItemKind::Flag(flag) => match flag {
                Flag::CaseInsensitive => mode.fold = on,
                Flag::MultiLine => {
                    (mode.start, mode.end) = if on {
                        (Look::StartLF, Look::EndLF)
                    } else {
                        (Look::Start, Look::End)
                    };
                }
                Flag::DotMatchesNewLine => mode.dot_newline = on,
                Flag::Unicode => mode.unicode = on,
                Flag::IgnoreWhitespace => {}
                Flag::SwapGreed | Flag::CRLF => return Err(Unsupported),
            },
        }
    }
    Ok(())
}

fn class(set: ClassUnicode) -> Hir {
    Hir::class(Class::Unicode(set))
}

fn one(c: char) -> ClassUnicode {
    ClassUnicode::new([ClassUnicodeRange::new(c, c)])
}

fn fold(set: &mut ClassUnicode) {
    let mut extra = Vec::new();
    for range in set.ranges() {
        for (low, high, shift) in [(b'a', b'z', b'A'), (b'A', b'Z', b'a')] {
            let from = range.start().max(low as char);
            let to = range.end().min(high as char);
            if from <= to {
                let moved = |c: char| (c as u8 - low + shift) as char;
                extra.push(ClassUnicodeRange::new(moved(from), moved(to)));
            }
        }
        let has = |c: char| range.start() <= c && c <= range.end();
        if has('k') || has('K') {
            extra.push(ClassUnicodeRange::new(KELVIN, KELVIN));
        }
        if has('s') || has('S') {
            extra.push(ClassUnicodeRange::new(LONG_S, LONG_S));
        }
    }
    for range in extra {
        set.push(range);
    }
}

fn literal(c: char, mode: Mode) -> Result<Hir, Unsupported> {
    if !c.is_ascii() && (mode.fold || !mode.unicode) {
        return Err(Unsupported);
    }
    if mode.fold && c.is_ascii_alphabetic() {
        let mut set = one(c);
        fold(&mut set);
        return Ok(class(set));
    }
    let mut buffer = [0; 4];
    Ok(Hir::literal(c.encode_utf8(&mut buffer).as_bytes().to_vec()))
}

fn ascii(kind: &ClassAsciiKind) -> ClassUnicode {
    let ranges: &[(char, char)] = match kind {
        ClassAsciiKind::Alnum => &[('0', '9'), ('A', 'Z'), ('a', 'z')],
        ClassAsciiKind::Alpha => &[('A', 'Z'), ('a', 'z')],
        ClassAsciiKind::Ascii => &[('\0', '\x7f')],
        ClassAsciiKind::Blank => &[('\t', '\t'), (' ', ' ')],
        ClassAsciiKind::Cntrl => &[('\0', '\x1f'), ('\x7f', '\x7f')],
        ClassAsciiKind::Digit => &[('0', '9')],
        ClassAsciiKind::Graph => &[('!', '~')],
        ClassAsciiKind::Lower => &[('a', 'z')],
        ClassAsciiKind::Print => &[(' ', '~')],
        ClassAsciiKind::Punct => &[('!', '/'), (':', '@'), ('[', '`'), ('{', '~')],
        ClassAsciiKind::Space => &[('\t', '\r'), (' ', ' ')],
        ClassAsciiKind::Upper => &[('A', 'Z')],
        ClassAsciiKind::Word => &[('0', '9'), ('A', 'Z'), ('_', '_'), ('a', 'z')],
        ClassAsciiKind::Xdigit => &[('0', '9'), ('A', 'F'), ('a', 'f')],
    };
    ClassUnicode::new(
        ranges
            .iter()
            .map(|(from, to)| ClassUnicodeRange::new(*from, *to)),
    )
}

fn members(item: &ClassSetItem, mode: Mode, set: &mut ClassUnicode) -> Result<(), Unsupported> {
    match item {
        ClassSetItem::Empty(_) => {}
        ClassSetItem::Literal(literal) => {
            if !literal.c.is_ascii() && mode.fold {
                return Err(Unsupported);
            }
            set.union(&one(literal.c));
        }
        ClassSetItem::Range(range) => {
            if !range.end.c.is_ascii() && mode.fold {
                return Err(Unsupported);
            }
            set.push(ClassUnicodeRange::new(range.start.c, range.end.c));
        }
        ClassSetItem::Ascii(named) => {
            let mut found = ascii(&named.kind);
            if mode.fold {
                fold(&mut found);
            }
            if named.negated {
                found.negate();
            }
            set.union(&found);
        }
        ClassSetItem::Bracketed(inner) => {
            set.union(&bracketed(&inner.kind, inner.negated, mode)?);
        }
        ClassSetItem::Union(union) => {
            for item in &union.items {
                members(item, mode, set)?;
            }
        }
        ClassSetItem::Unicode(_) | ClassSetItem::Perl(_) => return Err(Unsupported),
    }
    Ok(())
}

fn bracketed(kind: &ClassSet, negated: bool, mode: Mode) -> Result<ClassUnicode, Unsupported> {
    let ClassSet::Item(item) = kind else {
        return Err(Unsupported);
    };
    let mut set = ClassUnicode::empty();
    members(item, mode, &mut set)?;
    if mode.fold {
        fold(&mut set);
    }
    if negated {
        set.negate();
    }
    Ok(set)
}

fn translate(ast: &Ast, mode: &mut Mode) -> Result<Hir, Unsupported> {
    Ok(match ast {
        Ast::Empty(_) => Hir::empty(),
        Ast::Flags(set) => {
            apply(&set.flags, mode)?;
            Hir::empty()
        }
        Ast::Literal(found) => literal(found.c, *mode)?,
        Ast::Dot(_) => {
            if !mode.unicode {
                return Err(Unsupported);
            }
            let mut set = if mode.dot_newline {
                ClassUnicode::empty()
            } else {
                one('\n')
            };
            set.negate();
            class(set)
        }
        Ast::Assertion(assertion) => Hir::look(match assertion.kind {
            AssertionKind::StartLine => mode.start,
            AssertionKind::EndLine => mode.end,
            AssertionKind::StartText => Look::Start,
            AssertionKind::EndText => Look::End,
            AssertionKind::WordBoundary if !mode.unicode => Look::WordAscii,
            AssertionKind::NotWordBoundary if !mode.unicode => Look::WordAsciiNegate,
            _ => return Err(Unsupported),
        }),
        Ast::ClassUnicode(_) | Ast::ClassPerl(_) => return Err(Unsupported),
        Ast::ClassBracketed(found) => {
            if !mode.unicode {
                return Err(Unsupported);
            }
            class(bracketed(&found.kind, found.negated, *mode)?)
        }
        Ast::Repetition(found) => {
            let (min, max) = match &found.op.kind {
                RepetitionKind::ZeroOrOne => (0, Some(1)),
                RepetitionKind::ZeroOrMore => (0, None),
                RepetitionKind::OneOrMore => (1, None),
                RepetitionKind::Range(RepetitionRange::Exactly(n)) => (*n, Some(*n)),
                RepetitionKind::Range(RepetitionRange::AtLeast(n)) => (*n, None),
                RepetitionKind::Range(RepetitionRange::Bounded(a, b)) => (*a, Some(*b)),
            };
            Hir::repetition(Repetition {
                min,
                max,
                greedy: found.greedy,
                sub: Box::new(translate(&found.ast, mode)?),
            })
        }
        Ast::Group(group) => {
            let mut inner = *mode;
            let (index, name) = match &group.kind {
                GroupKind::CaptureIndex(index) => (Some(*index), None),
                GroupKind::CaptureName { name, .. } => {
                    (Some(name.index), Some(name.name.clone().into_boxed_str()))
                }
                GroupKind::NonCapturing(flags) => {
                    apply(flags, &mut inner)?;
                    (None, None)
                }
            };
            let sub = translate(&group.ast, &mut inner)?;
            match index {
                Some(index) => Hir::capture(Capture {
                    index,
                    name,
                    sub: Box::new(sub),
                }),
                None => sub,
            }
        }
        Ast::Alternation(found) => Hir::alternation(
            found
                .asts
                .iter()
                .map(|ast| translate(ast, mode))
                .collect::<Result<_, _>>()?,
        ),
        Ast::Concat(found) => Hir::concat(
            found
                .asts
                .iter()
                .map(|ast| translate(ast, mode))
                .collect::<Result<_, _>>()?,
        ),
    })
}

fn bytes(ranges: impl IntoIterator<Item = (u8, u8)>) -> Hir {
    Hir::class(Class::Bytes(ClassBytes::new(
        ranges
            .into_iter()
            .map(|(from, to)| ClassBytesRange::new(from, to)),
    )))
}

fn shorten(hir: &Hir) -> Hir {
    match hir.kind() {
        HirKind::Class(Class::Unicode(set)) => {
            let covers =
                |range: &ClassUnicodeRange| range.start() <= '\u{80}' && range.end() == char::MAX;
            if !set.ranges().last().is_some_and(covers) {
                return hir.clone();
            }
            let head = set
                .ranges()
                .iter()
                .filter(|range| range.start().is_ascii())
                .map(|range| (range.start() as u8, range.end().min('\x7f') as u8));
            Hir::concat(vec![
                bytes(head.chain([(0xc2, 0xf4)])),
                Hir::repetition(Repetition {
                    min: 0,
                    max: None,
                    greedy: true,
                    sub: Box::new(bytes([(0x80, 0xbf)])),
                }),
            ])
        }
        _ => with_parts(hir, shorten),
    }
}

fn with_parts(hir: &Hir, part: impl Fn(&Hir) -> Hir) -> Hir {
    match hir.kind() {
        HirKind::Repetition(found) => Hir::repetition(Repetition {
            min: found.min,
            max: found.max,
            greedy: found.greedy,
            sub: Box::new(part(&found.sub)),
        }),
        HirKind::Capture(found) => Hir::capture(Capture {
            index: found.index,
            name: found.name.clone(),
            sub: Box::new(part(&found.sub)),
        }),
        HirKind::Concat(subs) => Hir::concat(subs.iter().map(part).collect()),
        HirKind::Alternation(subs) => Hir::alternation(subs.iter().map(part).collect()),
        _ => hir.clone(),
    }
}

pub fn without_groups(hir: &Hir) -> Hir {
    match hir.kind() {
        HirKind::Capture(found) => without_groups(&found.sub),
        _ => with_parts(hir, without_groups),
    }
}

#[cfg(test)]
mod tests {
    use regex_syntax::Parser;

    use super::super::translated;
    use super::{check, parse};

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

    #[test]
    fn matches_the_official_translation() {
        for pattern in PATTERNS {
            for pattern in [pattern.to_owned(), translated(pattern).unwrap()] {
                if let Ok(official) = Parser::new().parse(&pattern) {
                    assert_eq!(parse(&pattern).unwrap(), official, "{pattern}");
                }
            }
        }
    }

    #[test]
    fn a_check_reports_the_syntax_error() {
        assert!(check("[a-z]+").is_ok());
        assert!(check("[a-z").unwrap_err().to_string().contains("unclosed"));
        for refused in [r"\pY", r"[a\pY]", "(?-u:[^a])", r"(?-u)\xff"] {
            assert!(check(refused).is_err(), "{refused}");
            assert!(Parser::new().parse(refused).is_err(), "{refused}");
        }
        for fine in [r"\pL", r"(?-u:\b)a", "(?-u:a)"] {
            assert!(check(fine).is_ok(), "{fine}");
        }
    }
}
