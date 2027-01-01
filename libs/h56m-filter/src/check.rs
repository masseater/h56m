use anyhow::{Context, Result, bail, ensure};

use crate::kind::{Kind, Want};
use crate::op::Op;
use crate::parse::{ATTRIBUTES, FINDING};
use crate::tree::Expr;
use crate::value::{Value, confidence};
use h56m_pattern as pattern;

const FACTS: [(&str, Kind); 14] = [
    ("secret", Kind::Text),
    ("match", Kind::Text),
    ("line", Kind::Text),
    ("rule_id", Kind::Text),
    ("description", Kind::Text),
    ("confidence", Kind::Text),
    ("context", Kind::Text),
    ("fragment_raw", Kind::Text),
    ("entropy", Kind::Text),
    ("captures", Kind::Captures),
    ("match_start_idx", Kind::Int),
    ("match_end_idx", Kind::Int),
    ("match_line_start_idx", Kind::Int),
    ("match_line_end_idx", Kind::Int),
];
const PATHS: [(&str, Kind); 1] = [("path", Kind::Text)];
const CLOSURES: [&str; 4] = ["all", "any", "filter", "map"];
const EXTREMES: [&str; 2] = ["max", "min"];
const FILTER_ONLY: [&str; 6] = [
    "entropy",
    "failsTokenEfficiency",
    "findMatch",
    "intersects",
    "setConfidence",
    "tokenRatio",
];
const UNSUPPORTED: [&str; 54] = [
    "abs",
    "bitand",
    "bitnand",
    "bitnot",
    "bitor",
    "bitshl",
    "bitshr",
    "bitushr",
    "bitxor",
    "ceil",
    "concat",
    "count",
    "crypto",
    "date",
    "duration",
    "find",
    "findIndex",
    "findLast",
    "findLastIndex",
    "first",
    "flatten",
    "float",
    "floor",
    "fromJSON",
    "fromPairs",
    "get",
    "groupBy",
    "hasPrefix",
    "hasSuffix",
    "indexOf",
    "keys",
    "last",
    "lastIndexOf",
    "mean",
    "median",
    "none",
    "now",
    "one",
    "reduce",
    "reverse",
    "round",
    "sort",
    "sortBy",
    "splitAfter",
    "sum",
    "take",
    "timezone",
    "toBase64",
    "toJSON",
    "toPairs",
    "trimPrefix",
    "trimSuffix",
    "type",
    "uniq",
];

fn signature(name: &str) -> Option<(&'static [Want], usize, Kind)> {
    Some(match name {
        "entropy" | "tokenRatio" => (&[Want::Text], 1, Kind::Float),
        "failsTokenEfficiency" => (&[Want::Text], 1, Kind::Bool),
        "matchesAny" | "containsAny" | "startsWithAny" | "intersects" => {
            (&[Want::TextOrWords, Want::Words], 2, Kind::Bool)
        }
        "findMatch" => (&[Want::Text, Want::Text], 2, Kind::Text),
        "setConfidence" | "lower" | "upper" | "trim" | "fromBase64" => {
            (&[Want::Text], 1, Kind::Text)
        }
        "len" => (&[Want::Sized], 1, Kind::Int),
        "int" => (&[Want::NumberOrText], 1, Kind::Int),
        "string" => (&[Want::Single], 1, Kind::Text),
        "replace" => (
            &[Want::Text, Want::Text, Want::Text, Want::Int],
            3,
            Kind::Text,
        ),
        "split" => (&[Want::Text, Want::Text], 2, Kind::list(Kind::Text)),
        "join" => (&[Want::Words, Want::Text], 1, Kind::Text),
        "repeat" => (&[Want::Text, Want::Int], 2, Kind::Text),
        _ => return None,
    })
}

fn is_function(name: &str) -> bool {
    signature(name).is_some() || CLOSURES.contains(&name) || EXTREMES.contains(&name)
}

fn literal(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Constant(Value::Text(text)) => std::str::from_utf8(text).ok(),
        _ => None,
    }
}

fn literals(expr: &Expr) -> Vec<&str> {
    match expr {
        Expr::List(items) => items.iter().filter_map(literal).collect(),
        other => literal(other).into_iter().collect(),
    }
}

fn check_literals(name: &str, last: &Expr) -> Result<()> {
    for written in literals(last) {
        match name {
            "matchesAny" | "findMatch" | "matches" => {
                pattern::read(written).with_context(|| format!("invalid regex {written:?}"))?;
            }
            "containsAny" => ensure!(!written.is_empty(), "containsAny cannot look for \"\""),
            "setConfidence" => {
                confidence(written.as_bytes())
                    .with_context(|| format!("invalid confidence {written:?}"))?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn listed(input: &str, known: &[(&str, Kind)], name: &str) -> Result<Kind> {
    let found = known.iter().find(|(known, _)| *known == name);
    found.map(|(_, kind)| kind.clone()).with_context(|| {
        let names: Vec<&str> = known.iter().map(|(name, _)| *name).collect();
        format!("{input} has no {name:?}, only {}", names.join(", "))
    })
}

fn alike(one: &Kind, other: &Kind) -> bool {
    let numbers = Want::Number.accepts(one) && Want::Number.accepts(other);
    numbers || one.clone().joined(other.clone()).is_some()
}

fn paired(what: &str, one: Kind, other: Kind) -> Result<Kind> {
    let refusal = format!("{what} takes two values of one kind, not {one} and {other}");
    one.joined(other).context(refusal)
}

struct Checker {
    prefilter: bool,
    names: Vec<(String, Kind)>,
    items: Vec<Kind>,
}

impl Checker {
    fn takes(&mut self, expr: &Expr, want: Want, what: &str) -> Result<Kind> {
        let kind = self.kind(expr)?;
        if want.accepts(&kind) {
            return Ok(kind);
        }
        let hint = if matches!(kind, Kind::Nil | Kind::Maybe(_)) {
            ", write x ?? y to give a value for nil"
        } else {
            ""
        };
        bail!("{what} takes {want}, not {kind}{hint}")
    }

    fn kind(&mut self, expr: &Expr) -> Result<Kind> {
        Ok(match expr {
            Expr::Constant(value) => Kind::of(value),
            Expr::Finding(_) if self.prefilter => {
                bail!("a prefilter has no {FINDING}, only {ATTRIBUTES}")
            }
            Expr::Finding(name) => listed(FINDING, &FACTS, name)?,
            Expr::Attribute(name) => listed(ATTRIBUTES, &PATHS, name)?,
            Expr::Name(name) => self.named(name)?,
            Expr::Item => self
                .items
                .last()
                .cloned()
                .context("# only stands in a closure")?,
            Expr::List(items) => self.list(items)?,
            Expr::Field(target, name) => self.field(target, name)?,
            Expr::Key(target, key) => self.key(target, key)?,
            Expr::MaybeField(target, name) => self.field(target, name)?.maybe(),
            Expr::MaybeKey(target, key) => self.key(target, key)?.maybe(),
            Expr::Slice(target, from, to) => {
                self.takes(from, Want::Int, "[:]")?;
                self.takes(to, Want::Int, "[:]")?;
                let kind = self.kind(target)?;
                ensure!(
                    matches!(kind, Kind::Text | Kind::List(_) | Kind::Nothing),
                    "[:] takes a text or a list, not {kind}"
                );
                kind
            }
            Expr::Not(value) => self.takes(value, Want::Bool, "!").map(|_| Kind::Bool)?,
            Expr::Negate(value) => self.takes(value, Want::Number, "-")?,
            Expr::All(parts) => self.conditions(parts, Op::And)?,
            Expr::Any(parts) => self.conditions(parts, Op::Or)?,
            Expr::Binary(op, left, right) => self.binary(*op, left, right)?,
            Expr::Choice(test, one, other) => {
                self.takes(test, Want::Bool, "the condition of ?")?;
                paired("? :", self.kind(one)?, self.kind(other)?)?
            }
            Expr::Let(name, value, body) => self.binding(name, value, body)?,
            Expr::Closure(_) => bail!("a closure only stands in {}", CLOSURES.join(", ")),
            Expr::Call(name, args) => self.call(name, args)?,
            Expr::MatchesAny(..) | Expr::ContainsAny(..) => Kind::Bool,
            Expr::FindMatch(..) => Kind::Text,
        })
    }

    fn named(&self, name: &str) -> Result<Kind> {
        let found = self.names.iter().rev().find(|(known, _)| known == name);
        if let Some((_, kind)) = found {
            return Ok(kind.clone());
        }
        match name {
            FINDING | ATTRIBUTES => bail!("{name} needs a written name after it, like {name}.path"),
            _ if is_function(name) => bail!("{name} is a function, write {name}(...)"),
            _ if UNSUPPORTED.contains(&name) => bail!("{name} is not supported"),
            _ => bail!("unknown name {name}"),
        }
    }

    fn list(&mut self, items: &[Expr]) -> Result<Kind> {
        let mut found = Kind::Nothing;
        for item in items {
            let kind = self.kind(item)?;
            ensure!(kind != Kind::Captures, "a list cannot hold the captures");
            let refusal = format!("a list takes values of one kind, not {found} and {kind}");
            found = found.joined(kind).context(refusal)?;
        }
        Ok(Kind::list(found))
    }

    fn field(&mut self, target: &Expr, name: &str) -> Result<Kind> {
        match self.kind(target)? {
            Kind::Captures => Ok(Kind::Text),
            Kind::Nothing => Ok(Kind::Nothing),
            kind => bail!("{kind} has no {name:?}"),
        }
    }

    fn key(&mut self, target: &Expr, key: &Expr) -> Result<Kind> {
        match self.kind(target)? {
            Kind::Captures => self.takes(key, Want::Text, "[] of the captures"),
            Kind::List(item) => {
                self.takes(key, Want::Int, "[] of a list")?;
                Ok(*item)
            }
            Kind::Text => bail!("[] cannot take one byte of a text, write x[0:1]"),
            kind => bail!("[] takes a list or the captures, not {kind}"),
        }
    }

    fn conditions(&mut self, parts: &[Expr], op: Op) -> Result<Kind> {
        for part in parts {
            self.takes(part, Want::Bool, op.sign())?;
        }
        Ok(Kind::Bool)
    }

    fn binary(&mut self, op: Op, left: &Expr, right: &Expr) -> Result<Kind> {
        let sign = op.sign();
        let mut both = |want| -> Result<Kind> {
            let (one, other) = (
                self.takes(left, want, sign)?,
                self.takes(right, want, sign)?,
            );
            ensure!(
                alike(&one, &other),
                "{sign} takes two values of one kind, not {one} and {other}"
            );
            Ok(one.joined(other).unwrap_or(Kind::Float))
        };
        Ok(match op {
            Op::Add => both(Want::NumberOrText)?,
            Op::Subtract | Op::Multiply => both(Want::Number)?,
            Op::Divide => both(Want::Number).map(|_| Kind::Float)?,
            Op::Remainder => both(Want::Int)?,
            Op::And | Op::Or => both(Want::Bool)?,
            Op::Less | Op::LessOrEqual | Op::More | Op::MoreOrEqual => {
                both(Want::NumberOrText).map(|_| Kind::Bool)?
            }
            Op::Contains | Op::StartsWith | Op::EndsWith | Op::Matches => {
                check_literals(sign, right)?;
                both(Want::Text).map(|_| Kind::Bool)?
            }
            Op::Equal | Op::Unequal => self.equality(sign, left, right)?,
            Op::In => self.membership(left, right)?,
            Op::Coalesce => self.coalesced(left, right)?,
        })
    }

    fn equality(&mut self, sign: &str, left: &Expr, right: &Expr) -> Result<Kind> {
        let (one, other) = (self.kind(left)?, self.kind(right)?);
        let captures = one == Kind::Captures || other == Kind::Captures;
        let fits = if captures {
            one == Kind::Nil || other == Kind::Nil
        } else {
            alike(&one, &other)
        };
        ensure!(
            fits,
            "{sign} takes two values of one kind, not {one} and {other}"
        );
        Ok(Kind::Bool)
    }

    fn membership(&mut self, left: &Expr, right: &Expr) -> Result<Kind> {
        let one = self.takes(left, Want::Single, "in")?;
        let fits = match self.kind(right)? {
            Kind::Captures => one == Kind::Text,
            Kind::List(item) => *item == Kind::Nothing || *item == one,
            other => bail!("in looks into a list or the captures, not {other}"),
        };
        ensure!(
            fits,
            "in cannot find {one} there, only a value of the same kind"
        );
        Ok(Kind::Bool)
    }

    fn coalesced(&mut self, left: &Expr, right: &Expr) -> Result<Kind> {
        let (one, other) = (self.kind(left)?, self.kind(right)?);
        ensure!(one != Kind::Captures, "?? cannot replace the captures");
        let refusal = format!("?? takes two values of one kind, not {one} and {other}");
        one.known().joined(other).context(refusal)
    }

    fn binding(&mut self, name: &str, value: &Expr, body: &Expr) -> Result<Kind> {
        let taken = [FINDING, ATTRIBUTES].contains(&name)
            || is_function(name)
            || UNSUPPORTED.contains(&name)
            || self.names.iter().any(|(known, _)| known == name);
        ensure!(
            !taken,
            "let cannot take the name {name}, it has a meaning already"
        );
        let kind = self.kind(value)?;
        self.names.push((name.to_owned(), kind));
        let body = self.kind(body);
        self.names.pop();
        body
    }

    fn closure(&mut self, name: &str, args: &[Expr]) -> Result<Kind> {
        let [list, Expr::Closure(body)] = args else {
            bail!("{name} takes a list and a closure, like {name}(list, {{# != \"\"}})");
        };
        let kind = self.kind(list)?;
        let Kind::List(item) = kind.clone() else {
            bail!("{name} takes a list, not {kind}");
        };
        self.items.push(*item);
        let body = if name == "map" {
            self.list(std::slice::from_ref(body)).and_then(|kind| {
                ensure!(kind != Kind::list(Kind::Nil), "map cannot give only nil");
                Ok(kind)
            })
        } else {
            self.takes(body, Want::Bool, &format!("the closure of {name}"))
        };
        self.items.pop();
        let body = body?;
        Ok(if name == "filter" { kind } else { body })
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> Result<Kind> {
        ensure!(
            !self.prefilter || !FILTER_ONLY.contains(&name),
            "a prefilter cannot call {name}"
        );
        if CLOSURES.contains(&name) {
            return self.closure(name, args);
        }
        if EXTREMES.contains(&name) {
            let [one, other] = args else {
                bail!("{name} takes 2 values, not {}", args.len());
            };
            let one = self.takes(one, Want::Number, name)?;
            return paired(name, one, self.takes(other, Want::Number, name)?);
        }
        let Some((wanted, least, gives)) = signature(name) else {
            ensure!(!UNSUPPORTED.contains(&name), "{name} is not supported");
            bail!("unknown function {name}");
        };
        let given = args.len();
        ensure!(
            (least..=wanted.len()).contains(&given),
            "{name} takes {} values, not {given}",
            if least < wanted.len() {
                format!("{least} or {}", wanted.len())
            } else {
                least.to_string()
            }
        );
        for (arg, want) in args.iter().zip(wanted) {
            self.takes(arg, *want, name)?;
        }
        if let Some(last) = args.last() {
            check_literals(name, last)?;
        }
        Ok(gives)
    }
}

fn check(expr: &Expr, prefilter: bool, what: &str) -> Result<()> {
    let mut checker = Checker {
        prefilter,
        names: Vec::new(),
        items: Vec::new(),
    };
    checker.takes(expr, Want::Bool, what).map(|_| ())
}

pub fn check_filter(expr: &Expr) -> Result<()> {
    check(expr, false, "a filter")
}

pub fn check_prefilter(expr: &Expr) -> Result<()> {
    check(expr, true, "a prefilter")
}

#[cfg(test)]
mod tests {
    use super::{check_filter, check_prefilter};
    use crate::parse::parse;

    const MISTAKES: [(&str, &str); 37] = [
        ("entropi(finding.secret) < 3", "unknown function entropi"),
        (
            "matchesAny(findings.secret, [\"a\"])",
            "unknown name findings",
        ),
        (
            "finding.secrets == \"\"",
            "finding has no \"secrets\", only secret, match, line",
        ),
        (
            "attributes[\"file\"] == \"\"",
            "attributes has no \"file\", only path",
        ),
        (
            "let name = \"secret\"; finding[name] == \"\"",
            "finding needs a written name after it, like finding.path",
        ),
        (
            "matchesAny(finding.secret)",
            "matchesAny takes 2 values, not 1",
        ),
        (
            "replace(finding.secret, \"a\") == \"\"",
            "replace takes 3 or 4 values, not 2",
        ),
        (
            "matchesAny(finding.secret, \"a\")",
            "matchesAny takes a list of texts, not a text",
        ),
        (
            "matchesAny(finding.secret, [\"ok\", \"(\"])",
            "invalid regex \"(\"",
        ),
        (
            "matchesAny(finding.secret, [`[[:foo:]]`])",
            "unknown character class [:foo:]",
        ),
        ("finding.secret matches \"[\"", "invalid regex \"[\""),
        (
            "containsAny(finding.secret, [\"a\", \"\"])",
            "containsAny cannot look for \"\"",
        ),
        (
            "entropy(finding.secret)",
            "a filter takes true or false, not a decimal number",
        ),
        (
            "entropy(finding.match_start_idx) < 3",
            "entropy takes a text, not a whole number",
        ),
        (
            "finding.secret == 3",
            "== takes two values of one kind, not a text and a whole number",
        ),
        (
            "[1, 2] == [1.0, 2.0]",
            "not a list of whole numbers and a list of decimal numbers",
        ),
        (
            "[1, \"a\"] == nil",
            "a list takes values of one kind, not a whole number and a text",
        ),
        (
            "[finding.captures] == nil",
            "a list cannot hold the captures",
        ),
        (
            "setConfidence(\"certain\") == \"\"",
            "invalid confidence \"certain\": setConfidence takes low, medium or high",
        ),
        (
            "any(finding.secret, {# == \"a\"})",
            "any takes a list, not a text",
        ),
        ("any([\"a\"], \"a\")", "any takes a list and a closure"),
        ("map([\"a\"], {nil}) == nil", "map cannot give only nil"),
        (
            "len({\"a\"}) == 1",
            "a closure only stands in all, any, filter, map",
        ),
        ("# == \"a\"", "# only stands in a closure"),
        (
            "finding.secret[0] == \"a\"",
            "[] cannot take one byte of a text, write x[0:1]",
        ),
        (
            "int(true) == 1",
            "int takes a number or a text, not true or false",
        ),
        (
            "max(1, 2.0) == 2.0",
            "max takes two values of one kind, not a whole number and a decimal number",
        ),
        (
            "len(finding.captures?.host) == 1",
            "len takes a text, a list or the captures, not a text or nil, write x ?? y",
        ),
        (
            "true ? \"a\" : 1",
            "? : takes two values of one kind, not a text and a whole number",
        ),
        ("\"a\" in [1]", "in cannot find a text there"),
        ("\"a\" in \"abc\"", "in looks into a list or the captures"),
        (
            "let finding = 1; finding == 1",
            "let cannot take the name finding",
        ),
        ("let a = 1; let a = 2; a == 2", "let cannot take the name a"),
        ("let len = 1; len == 1", "let cannot take the name len"),
        ("len == 1", "len is a function, write len(...)"),
        (
            "hasPrefix(finding.secret, \"a\")",
            "hasPrefix is not supported",
        ),
        ("crypto[\"md5\"] == \"\"", "crypto is not supported"),
    ];

    fn mistake(source: &str) -> String {
        format!("{:#}", check_filter(&parse(source).unwrap()).unwrap_err())
    }

    #[test]
    fn names_the_mistake() {
        for (source, expected) in MISTAKES {
            let refusal = mistake(source);
            assert!(refusal.contains(expected), "{source}: {refusal}");
        }
    }

    #[test]
    fn checks_every_level_of_a_nested_max_once() {
        let nested = |levels: usize, innermost: &str| {
            let (open, close) = ("max(1, ".repeat(levels), ")".repeat(levels));
            format!("{open}{innermost}{close} == 1")
        };
        assert!(check_filter(&parse(&nested(98, "1")).unwrap()).is_ok());
        let refusal = mistake(&nested(98, "1.5"));
        assert_eq!(
            refusal,
            "max takes two values of one kind, not a whole number and a decimal number"
        );
    }

    #[test]
    fn a_prefilter_knows_only_the_path() {
        let of = |source: &str| check_prefilter(&parse(source).unwrap());
        assert!(of("matchesAny(attributes.path, [\"^a\"])").is_ok());
        for (source, expected) in [
            (
                "len(finding.secret) < 3",
                "a prefilter has no finding, only attributes",
            ),
            (
                "entropy(attributes.path) < 3",
                "a prefilter cannot call entropy",
            ),
            ("len(attributes.path)", "a prefilter takes true or false"),
        ] {
            let refusal = of(source).unwrap_err().to_string();
            assert!(refusal.contains(expected), "{source}: {refusal}");
        }
    }
}
