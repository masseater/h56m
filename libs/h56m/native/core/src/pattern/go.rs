use anyhow::{Result, bail};

const NAMES: [&str; 14] = [
    "alnum", "alpha", "ascii", "blank", "cntrl", "digit", "graph", "lower", "print", "punct",
    "space", "upper", "word", "xdigit",
];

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

fn named(rest: &str) -> Result<Option<&str>> {
    let Some(end) = rest
        .strip_prefix("[:")
        .and_then(|after| after.find(":]"))
        .map(|end| end + 4)
    else {
        return Ok(None);
    };
    let name = &rest[2..end - 2];
    if NAMES.contains(&name.strip_prefix('^').unwrap_or(name)) {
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

fn after_number(rest: &str) -> Option<&str> {
    let end = rest
        .find(|letter: char| !letter.is_ascii_digit())
        .unwrap_or(rest.len());
    (end == 1 || end > 1 && !rest.starts_with('0')).then(|| &rest[end..])
}

fn repeats(rest: &str) -> bool {
    let end = after_number(rest).and_then(|after| match after.strip_prefix(',') {
        Some(open) if open.starts_with('}') => Some(open),
        Some(most) => after_number(most),
        None => Some(after),
    });
    end.is_some_and(|end| end.starts_with('}'))
}

pub fn translated(pattern: &str) -> Result<String> {
    let mut out = String::with_capacity(pattern.len());
    let mut at = 0;
    while at < pattern.len() {
        let rest = &pattern[at..];
        let atom = atom(rest);
        at += atom.len();
        match atom {
            "[" => at += push_class(&rest[1..], &mut out)?,
            "{" if !repeats(&rest[1..]) => out.push_str("\\{"),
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
    fn the_short_classes_and_borders_are_ascii() {
        assert!(!matches(r"\d", "٣"));
        assert!(!matches(r"\w", "é"));
        assert!(!matches(r"\s", "\u{b}"));
        assert!(matches(r"é\bfoo", "éfoo"));
        assert!(matches(r"\<a\>", "<a>"));
    }

    #[test]
    fn refuses_a_class_name_that_does_not_exist() {
        let refusal = translated("[[:alhpa:]]").unwrap_err().to_string();
        assert_eq!(refusal, "unknown character class [:alhpa:]");
    }
}
