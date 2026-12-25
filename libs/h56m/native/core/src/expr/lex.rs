use std::fmt;

use anyhow::{Context, Result, anyhow, bail, ensure};

const SYMBOLS: [&str; 34] = [
    "??", "?.", "||", "&&", "==", "!=", "<=", ">=", "..", "::", "**", "(", ")", "[", "]", "{", "}",
    ",", ":", ";", "?", "!", "<", ">", "+", "-", "*", "/", "%", "=", ".", "#", "|", "^",
];

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Int(i64),
    Float(f64),
    Text(String),
    Name(String),
    Symbol(&'static str),
    End,
}

impl fmt::Display for Token {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(_) | Self::Float(_) => out.write_str("a number"),
            Self::Text(_) => out.write_str("a text"),
            Self::Name(name) => out.write_str(name),
            Self::Symbol(symbol) => out.write_str(symbol),
            Self::End => out.write_str("the end"),
        }
    }
}

fn escaped(letter: char, quote: char) -> Result<char> {
    Ok(match letter {
        'a' => '\u{7}',
        'b' => '\u{8}',
        'f' => '\u{c}',
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'v' => '\u{b}',
        '\\' => '\\',
        same if same == quote => quote,
        other => bail!("a text cannot hold \\{other}, write \\\\{other} or use backquotes"),
    })
}

fn quoted(source: &str, quote: char) -> Result<(String, usize)> {
    let mut text = String::new();
    let mut letters = source.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            _ if letter == quote => return Ok((text, at + 1)),
            '\n' => bail!("a text in {quote} ends before the line does, use backquotes"),
            '\\' => {
                let (_, next) = letters.next().context("a text has no end")?;
                text.push(escaped(next, quote)?);
            }
            _ => text.push(letter),
        }
    }
    bail!("a text has no end")
}

fn raw(source: &str) -> Result<(String, usize)> {
    let mut text = String::new();
    let mut from = 0;
    loop {
        let end = source[from..].find('`').context("a text has no end")? + from;
        text.push_str(&source[from..end]);
        from = end + 1;
        if !source[from..].starts_with('`') {
            return Ok((text, from));
        }
        text.push('`');
        from += 1;
    }
}

const fn in_name(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || letter == '_'
}

fn run(source: &str, belongs: impl Fn(char) -> bool) -> usize {
    source
        .find(|letter| !belongs(letter))
        .unwrap_or(source.len())
}

fn number(source: &str) -> Result<(Token, usize)> {
    let whole = run(source, |letter| letter.is_ascii_digit());
    let fraction = source[whole..].strip_prefix('.').map_or(0, |rest| {
        run(rest, |letter| letter.is_ascii_digit()) + usize::from(!rest.starts_with('.'))
    });
    let end = whole + fraction;
    let clean = !source[..end].ends_with('.') && !source[end..].starts_with(in_name);
    ensure!(
        clean,
        "a number takes digits and at most one decimal point, like 12 or 0.5"
    );
    let written = &source[..end];
    let token = if fraction == 0 {
        written.parse().map(Token::Int).ok()
    } else {
        written
            .parse()
            .ok()
            .filter(|number: &f64| number.is_finite())
            .map(Token::Float)
    };
    Ok((
        token.ok_or_else(|| anyhow!("the number {written} is too large"))?,
        end,
    ))
}

fn blank(source: &str) -> Result<usize> {
    if let Some(comment) = source.strip_prefix("/*") {
        let end = comment.find("*/").context("a comment has no end")?;
        return Ok(end + 4);
    }
    if source.starts_with("//") {
        return Ok(source.find('\n').unwrap_or(source.len()));
    }
    Ok(run(source, char::is_whitespace))
}

fn next(source: &str) -> Result<(Token, usize)> {
    let Some(first) = source.chars().next() else {
        return Ok((Token::End, 0));
    };
    let rest = &source[first.len_utf8()..];
    Ok(match first {
        '"' | '\'' => {
            let (text, end) = quoted(rest, first)?;
            (Token::Text(text), end + 1)
        }
        '`' => {
            let (text, end) = raw(rest)?;
            (Token::Text(text), end + 1)
        }
        '0'..='9' => number(source)?,
        _ if in_name(first) => {
            let end = run(source, in_name);
            (Token::Name(source[..end].to_owned()), end)
        }
        '#' if rest.starts_with(in_name) => {
            bail!(
                "#{} is not supported, # alone is the item",
                &rest[..run(rest, in_name)]
            )
        }
        '$' => bail!("a name cannot hold $"),
        _ if first.is_alphabetic() => bail!("a name takes only the letters a to z, digits and _"),
        _ => {
            let symbol = SYMBOLS
                .iter()
                .find(|symbol| source.starts_with(**symbol))
                .ok_or_else(|| anyhow!("unexpected character {first:?}"))?;
            (Token::Symbol(symbol), symbol.len())
        }
    })
}

pub fn tokens(source: &str) -> Result<Vec<Token>> {
    let mut found = Vec::new();
    let mut at = 0;
    loop {
        let skipped = blank(&source[at..])?;
        if skipped > 0 {
            at += skipped;
            continue;
        }
        let (token, width) = next(&source[at..])?;
        at += width;
        let last = token == Token::End;
        found.push(token);
        if last {
            return Ok(found);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Token, tokens};

    fn text_of(source: &str) -> String {
        match tokens(source).unwrap().remove(0) {
            Token::Text(text) => text,
            other => panic!("{source}: {other:?}"),
        }
    }

    #[test]
    fn reads_every_way_to_write_a_text() {
        assert_eq!(text_of(r#""a\n\t\\\"'""#), "a\n\t\\\"'");
        assert_eq!(text_of(r"'\a\b\f\r\v\''"), "\u{7}\u{8}\u{c}\r\u{b}'");
        assert_eq!(text_of(r"`\d ``quoted`` \`"), r"\d `quoted` \");
        assert_eq!(text_of("`one\ntwo`"), "one\ntwo");
        assert_eq!(text_of("``"), "");
    }

    #[test]
    fn skips_spaces_and_comments() {
        let source = "a // b `\n\u{a0}/* c \" */ d//";
        let names = [Token::Name("a".to_owned()), Token::Name("d".to_owned())];
        assert_eq!(tokens(source).unwrap()[..2], names);
    }

    #[test]
    fn reads_numbers_in_decimal() {
        assert_eq!(tokens("017").unwrap()[0], Token::Int(17));
        assert_eq!(
            tokens("9223372036854775807").unwrap()[0],
            Token::Int(i64::MAX)
        );
        assert_eq!(tokens("0.50").unwrap()[0], Token::Float(0.5));
        assert_eq!(tokens("1..2").unwrap()[1], Token::Symbol(".."));
    }

    #[test]
    fn refuses_what_would_be_read_in_another_way() {
        for (source, expected) in [
            (
                r#""\d""#,
                r"a text cannot hold \d, write \\d or use backquotes",
            ),
            (r#""\x41""#, r"a text cannot hold \x"),
            (r#""\'""#, r"a text cannot hold \'"),
            ("\"a\nb\"", "use backquotes"),
            ("\"a", "a text has no end"),
            ("`a``", "a text has no end"),
            ("\"a\\", "a text has no end"),
            ("/* a", "a comment has no end"),
            ("9223372036854775808", "is too large"),
            ("1e3", "a number takes digits"),
            ("1.", "a number takes digits"),
            ("1_000", "a number takes digits"),
            ("0x1F", "a number takes digits"),
            ("1.5e3", "a number takes digits"),
            ("#index", "#index is not supported, # alone is the item"),
            ("$env", "a name cannot hold $"),
            ("é", "a name takes only"),
            ("1 @ 2", "unexpected character '@'"),
        ] {
            let refusal = tokens(source).unwrap_err().to_string();
            assert!(refusal.contains(expected), "{source}: {refusal}");
        }
    }
}
