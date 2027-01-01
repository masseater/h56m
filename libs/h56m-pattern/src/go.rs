use anyhow::{Result, bail};

pub type Letters = &'static [(char, char)];

const CLASSES: [(&str, Letters); 14] = [
    ("alnum", &[('0', '9'), ('A', 'Z'), ('a', 'z')]),
    ("alpha", &[('A', 'Z'), ('a', 'z')]),
    ("ascii", &[('\0', '\x7f')]),
    ("blank", &[('\t', '\t'), (' ', ' ')]),
    ("cntrl", &[('\0', '\x1f'), ('\x7f', '\x7f')]),
    ("digit", &[('0', '9')]),
    ("graph", &[('!', '~')]),
    ("lower", &[('a', 'z')]),
    ("print", &[(' ', '~')]),
    ("punct", &[('!', '/'), (':', '@'), ('[', '`'), ('{', '~')]),
    ("space", &[('\t', '\r'), (' ', ' ')]),
    ("upper", &[('A', 'Z')]),
    ("word", &[('0', '9'), ('A', 'Z'), ('_', '_'), ('a', 'z')]),
    ("xdigit", &[('0', '9'), ('A', 'F'), ('a', 'f')]),
];
pub const SPACES: Letters = &[('\t', '\n'), ('\x0c', '\r'), (' ', ' ')];

fn first(rest: &str) -> &str {
    rest.chars()
        .next()
        .map_or("", |letter| &rest[..letter.len_utf8()])
}

fn escape(rest: &str) -> &str {
    let letter = first(&rest[1..]);
    let end = 1 + letter.len();
    if !matches!(letter, "p" | "P" | "x") {
        return &rest[..end];
    }
    if rest[end..].starts_with('{') {
        return rest.find('}').map_or(rest, |close| &rest[..=close]);
    }
    let digits = if letter == "x" { 2 } else { 1 };
    let more = rest[end..].chars().take(digits).map(char::len_utf8);
    &rest[..end + more.sum::<usize>()]
}

fn atom(rest: &str) -> &str {
    if rest.starts_with('\\') {
        escape(rest)
    } else {
        first(rest)
    }
}

const fn ascii_set(letter: u8) -> Option<&'static str> {
    Some(match letter {
        b'd' => "[:digit:]",
        b'D' => "[:^digit:]",
        b'w' => "[:word:]",
        b'W' => "[:^word:]",
        b's' => "[\\t\\n\\f\\r ]",
        b'S' => "[^\\t\\n\\f\\r ]",
        _ => return None,
    })
}

const fn set_of(escape: &str) -> Option<&str> {
    match escape.as_bytes() {
        [b'\\', b'p' | b'P', ..] => Some(escape),
        [b'\\', letter] => ascii_set(*letter),
        _ => None,
    }
}

pub fn letters(name: &str) -> Option<Letters> {
    let found = CLASSES.iter().find(|(known, _)| *known == name);
    found.map(|(_, letters)| *letters)
}

pub fn named(rest: &str) -> Result<Option<&str>> {
    let Some(end) = rest
        .strip_prefix("[:")
        .and_then(|after| after.find(":]"))
        .map(|end| end + 4)
    else {
        return Ok(None);
    };
    let name = &rest[2..end - 2];
    if letters(name.strip_prefix('^').unwrap_or(name)).is_some() {
        Ok(Some(&rest[..end]))
    } else {
        bail!("unknown character class [:{name}:]")
    }
}

fn push_literal(atom: &str, out: &mut String) {
    match atom {
        "\\<" | "\\>" => out.push_str(&atom[1..]),
        "[" | "]" | "&" | "~" | "-" | "^" => {
            out.push('\\');
            out.push_str(atom);
        }
        _ => out.push_str(atom),
    }
}

fn push_class(rest: &str, out: &mut String) -> Result<usize> {
    let mut at = usize::from(rest.starts_with('^'));
    out.push('[');
    out.push_str(&rest[..at]);
    let start = at;
    while at < rest.len() {
        let left = &rest[at..];
        if left.starts_with(']') && at > start {
            out.push(']');
            return Ok(at + 1);
        }
        if let Some(name) = named(left)? {
            out.push_str(name);
            at += name.len();
            continue;
        }
        let low = atom(left);
        at += low.len();
        if let Some(set) = set_of(low) {
            out.push_str(set);
            continue;
        }
        push_literal(low, out);
        let high = rest[at..].strip_prefix('-').map_or("", atom);
        if !high.is_empty() && high != "]" {
            out.push('-');
            push_literal(high, out);
            at += 1 + high.len();
        }
    }
    Ok(at)
}

fn number(rest: &str) -> Option<(&str, &str)> {
    let end = rest
        .find(|letter: char| !letter.is_ascii_digit())
        .unwrap_or(rest.len());
    (end == 1 || end > 1 && !rest.starts_with('0')).then(|| rest.split_at(end))
}

pub fn count(rest: &str) -> Option<(&str, Option<&str>, &str)> {
    let (min, after) = number(rest)?;
    let (max, end) = match after.strip_prefix(',') {
        Some(open) if open.starts_with('}') => (None, open),
        Some(most) => number(most).map(|(max, end)| (Some(max), end))?,
        None => (Some(min), after),
    };
    Some((min, max, end.strip_prefix('}')?))
}

fn head(rest: &str) -> Result<&str> {
    let inner = rest.strip_prefix("(?").unwrap_or_default();
    let named = inner.strip_prefix('P').unwrap_or(inner);
    if matches!(named.as_bytes(), [b'<', next, ..] if !b"=!".contains(next)) {
        return Ok(rest.find('>').map_or("(", |end| &rest[..=end]));
    }
    let flags = inner.find(|letter: char| !"imsRuU-".contains(letter));
    match flags.filter(|at| inner[*at..].starts_with('x')) {
        Some(at) => bail!("invalid or unsupported Perl syntax: `{}`", &rest[..at + 3]),
        None => Ok("("),
    }
}

fn repetition(rest: &str) -> Option<&str> {
    let after = match rest.strip_prefix('{') {
        Some(inner) => count(inner)?.2,
        None => rest.strip_prefix(['*', '+', '?'])?,
    };
    let after = after.strip_prefix('?').unwrap_or(after);
    Some(&rest[..rest.len() - after.len()])
}

pub fn translated(pattern: &str) -> Result<String> {
    let mut out = String::with_capacity(pattern.len());
    let mut at = 0;
    let mut last = None;
    while at < pattern.len() {
        let rest = &pattern[at..];
        let found = repetition(rest);
        if let (Some(one), Some(other)) = (last, found) {
            bail!("invalid nested repetition operator: `{one}{other}`");
        }
        last = found;
        if let Some(operator) = found {
            out.push_str(operator);
            at += operator.len();
            continue;
        }
        let atom = atom(rest);
        at += atom.len();
        match atom {
            "[" => at += push_class(&rest[1..], &mut out)?,
            "{" => out.push_str("\\{"),
            "(" => {
                let head = head(rest)?;
                out.push_str(head);
                at += head.len() - 1;
            }
            "\\b" | "\\B" => {
                out.push_str("(?-u:");
                out.push_str(atom);
                out.push(')');
            }
            "\\<" | "\\>" => out.push_str(&atom[1..]),
            _ => match set_of(atom) {
                Some(set) if set.starts_with("[:") => {
                    out.push('[');
                    out.push_str(set);
                    out.push(']');
                }
                Some(set) => out.push_str(set),
                None => out.push_str(atom),
            },
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use regex::Regex;

    use super::translated;

    fn matches(pattern: &str, text: &str) -> bool {
        let translated = translated(pattern).unwrap();
        Regex::new(&format!("^(?:{translated})$"))
            .unwrap_or_else(|error| panic!("{pattern}: {error}"))
            .is_match(text)
    }

    #[test]
    fn reads_unicode_classes_and_code_points() {
        for (pattern, text) in [
            (r"\p{L}+", "aé字"),
            (r"\p{Greek}\pL", "λx"),
            (r"\P{L}\PL", "1-"),
            (r"[\p{L}\d]{3}", "é1a"),
            (r"[\pL-z]+", "a-z"),
            (r"\x{61}\x62[\x{63}-\x{65}]", "abd"),
        ] {
            assert!(matches(pattern, text), "{pattern}");
        }
        assert!(!matches(r"\p{L}", "p{L}"));
        assert!(!matches(r"\x{61}", "x{61}"));
    }

    #[test]
    fn a_class_has_no_operators_and_no_inner_classes() {
        for (pattern, members, others) in [
            ("[a&&b]", "a&b", "c"),
            ("[a~~b]", "a~b", "c"),
            ("[+--]", "+,-", "*."),
            ("[--/]", "-./", ",0"),
            ("[a[b]", "a[b", "c]"),
            ("[[a-c]", "[abc", "d]"),
            ("[]a]", "]a", "b["),
            ("[^]a]", "b[", "]a"),
            (r"[\s-x]", " \t-x", "a0"),
            (r"[\w-.]", "a_-.", "/ "),
            (r"[\d--/]", "7-./", ",a"),
            (r"[\<\>]", "<>", "\\"),
            ("[[:alpha:]-0]", "a-0", "1"),
            ("[a-]", "a-", "b"),
            ("[^^]", "a", "^"),
        ] {
            for member in members.chars() {
                assert!(matches(pattern, &member.to_string()), "{pattern} {member}");
            }
            for other in others.chars() {
                assert!(!matches(pattern, &other.to_string()), "{pattern} {other}");
            }
        }
    }

    #[test]
    fn only_a_complete_count_repeats() {
        for (pattern, text) in [
            ("a{2}", "aa"),
            ("a{0,1}", "a"),
            ("a{2,}", "aaa"),
            ("a{10}", "aaaaaaaaaa"),
            ("a{,2}", "a{,2}"),
            ("a{02}", "a{02}"),
            ("a{2,01}", "a{2,01}"),
            ("a{x}", "a{x}"),
            ("a{2", "a{2"),
            (r"\bfoo\b{start}", "foo{start}"),
        ] {
            assert!(matches(pattern, text), "{pattern}");
        }
    }

    #[test]
    fn refuses_a_repetition_of_a_repetition_like_go() {
        for (pattern, operators) in [
            ("a**", "**"),
            ("a{2}{3}", "{2}{3}"),
            ("[0-9a-f]{32}+", "{32}+"),
            ("a+?{2,}?", "+?{2,}?"),
            ("a{1,}?+", "{1,}?+"),
            ("a???", "???"),
        ] {
            let refusal = crate::Matcher::read(pattern).unwrap_err();
            let expected = format!("invalid nested repetition operator: `{operators}`");
            assert!(format!("{refusal:#}").contains(&expected), "{refusal:#}");
        }
        for (pattern, text) in [
            ("a{2}?", "aa"),
            ("(?:a{2}){2}", "aaaa"),
            ("a*(?:b)?", "ab"),
            ("a*{,2}", "aa{,2}"),
        ] {
            assert!(matches(pattern, text), "{pattern}");
        }
    }

    #[test]
    fn the_short_classes_and_borders_are_ascii() {
        assert!(!matches(r"\d", "٣"));
        assert!(!matches(r"\w", "é"));
        assert!(!matches(r"\s", "\u{b}"));
        for (pattern, text) in [(r"\D", "٣"), (r"\W", "é"), (r"\S", "\u{b}")] {
            assert!(matches(pattern, text), "{pattern}");
            assert!(matches(&format!("[{pattern}]"), text), "[{pattern}]");
        }
        assert!(matches(r"é\bfoo", "éfoo"));
        assert!(matches(r"\<a\>", "<a>"));
    }

    #[test]
    fn a_group_name_is_no_pattern() {
        assert!(matches("(?P<a[b>[a-c]+)", "abc"));
        assert_eq!(
            translated(r"(?<a[b>[&]\b)").unwrap(),
            r"(?<a[b>[\&](?-u:\b))"
        );
        assert_eq!(translated("(?<=[&])").unwrap(), r"(?<=[\&])");
    }

    #[test]
    fn refuses_the_flag_of_comments_like_go() {
        for (pattern, head) in [
            ("(?x)a # [", "(?x"),
            (r"(?i-x:\b)", "(?i-x"),
            (r"a(?sx) # \b", "(?sx"),
        ] {
            let refusal = translated(pattern).unwrap_err().to_string();
            let expected = format!("invalid or unsupported Perl syntax: `{head}`");
            assert_eq!(refusal, expected);
        }
        assert!(matches(r"(?i:x)\(\?x\)", "X(?x)"));
    }

    #[test]
    fn an_unknown_flag_before_the_flag_of_comments_keeps_its_own_refusal() {
        let refusal = crate::Matcher::read("(?rx)a").unwrap_err();
        assert!(format!("{refusal:#}").contains("unrecognized flag"));
    }

    #[test]
    fn refuses_a_class_name_that_does_not_exist() {
        let refusal = translated("[[:alhpa:]]").unwrap_err().to_string();
        assert_eq!(refusal, "unknown character class [:alhpa:]");
    }
}
