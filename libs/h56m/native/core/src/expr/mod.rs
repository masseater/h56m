mod check;
mod constants;
mod kind;
mod lex;
mod op;
mod parse;
mod shared;
mod tree;
mod value;

use std::cell::RefCell;
use std::cmp::Ordering;

use anyhow::{Context, Result, anyhow, bail, ensure};

use crate::pattern::Matcher;
use crate::text;

pub use check::{check_filter, check_prefilter};
pub use constants::Constants;
pub use parse::parse;
pub use tree::Expr;
pub use value::Value;

use constants::{patterns, terms};
use op::Op;
use value::{calculated, confidence};

const LARGEST: usize = 1_000_000;

pub trait Facts {
    fn get(&self, name: &str) -> Value;
}

pub struct Scope<'a> {
    pub finding: &'a dyn Facts,
    pub path: &'a Value,
    pub confidence: RefCell<Option<String>>,
}

impl<'a> Scope<'a> {
    pub fn new(finding: &'a dyn Facts, path: &'a Value) -> Self {
        Self {
            finding,
            path,
            confidence: RefCell::new(None),
        }
    }
}

struct Machine<'e, 's> {
    scope: &'s Scope<'s>,
    names: Vec<(&'e str, Value)>,
    item: Option<Value>,
    used: usize,
}

fn any_text(value: &Value, test: impl Fn(&[u8]) -> bool) -> Result<Value> {
    Ok(Value::Bool(value.words()?.into_iter().any(test)))
}

fn matches_any(value: &Value, matcher: &Matcher) -> Result<Value> {
    any_text(value, |bytes| {
        matcher.is_match(text::decoded(bytes).as_bytes())
    })
}

fn contains_any(value: &Value, terms: &aho_corasick::AhoCorasick) -> Result<Value> {
    any_text(value, |bytes| terms.is_match(&text::lower(bytes)))
}

fn find_match(value: &Value, matcher: &Matcher) -> Result<Value> {
    let bytes = value.bytes()?;
    let decoded = text::decoded(bytes);
    let place = |at| text::source_offset(bytes, at);
    Ok(matcher.find(&decoded).map_or_else(
        || Value::text(""),
        |(start, end)| Value::text(&bytes[place(start)..place(end)]),
    ))
}

fn utf8(text: &[u8]) -> Result<&str> {
    std::str::from_utf8(text).map_err(|_| anyhow!("a text to look for is not UTF-8"))
}

fn written(words: &Value) -> Result<Vec<&str>> {
    words.words()?.into_iter().map(utf8).collect()
}

fn whole(value: &Value) -> Result<i64> {
    match value {
        Value::Text(text) => utf8(text)
            .ok()
            .and_then(|text| text.parse().ok())
            .context("int takes a text that holds a whole number"),
        Value::Float(number) => {
            let limit = (1_u64 << 63) as f64;
            ensure!(
                *number >= -limit && *number < limit,
                "int takes a number that fits in 64 bits"
            );
            Ok(*number as i64)
        }
        _ => value.whole(),
    }
}

fn single(value: &Value) -> Result<Value> {
    Ok(match value {
        Value::Text(_) => value.clone(),
        Value::Bool(flag) => Value::text(flag.to_string()),
        Value::Float(number) => Value::text(text::decimal(*number)),
        _ => Value::text(value.whole()?.to_string()),
    })
}

fn extreme(values: &[Value], wanted: Ordering) -> Result<Value> {
    let [one, other] = values else {
        bail!("expected two numbers");
    };
    let other_wins = other.order(one)? == Some(wanted);
    Ok(if other_wins { other } else { one }.clone())
}

impl<'e> Machine<'e, '_> {
    fn grow(&mut self, size: usize) -> Result<()> {
        self.used = self.used.saturating_add(size);
        ensure!(self.used < LARGEST, "the calculation takes too much memory");
        Ok(())
    }

    fn eval(&mut self, expr: &'e Expr) -> Result<Value> {
        Ok(match expr {
            Expr::Constant(value) => value.clone(),
            Expr::Finding(name) => self.scope.finding.get(name),
            Expr::Attribute(_) => self.scope.path.clone(),
            Expr::Name(name) => self
                .names
                .iter()
                .rev()
                .find(|(known, _)| known == name)
                .map(|(_, value)| value.clone())
                .context("unknown name")?,
            Expr::Item => self.item.clone().context("# only stands in a closure")?,
            Expr::List(items) => {
                let items = self.each(items)?;
                self.grow(items.len())?;
                Value::List(items.into())
            }
            Expr::Field(target, name) => self.eval(target)?.capture(name)?,
            Expr::Key(target, key) => self.eval(target)?.item(&self.eval(key)?)?,
            Expr::MaybeField(target, name) => match self.eval(target)? {
                target if target.is_nil() => Value::Nil,
                target => target.capture(name)?,
            },
            Expr::MaybeKey(target, key) => match self.eval(target)? {
                target if target.is_nil() => Value::Nil,
                target => target.item(&self.eval(key)?)?,
            },
            Expr::Slice(target, from, to) => {
                let target = self.eval(target)?;
                let to = self.eval(to)?.whole()?;
                target.slice(self.eval(from)?.whole()?, to)?
            }
            Expr::Not(value) => Value::Bool(!self.eval(value)?.flag()?),
            Expr::Negate(value) => self.eval(value)?.negated()?,
            Expr::All(parts) => self.conditions(parts, false)?,
            Expr::Any(parts) => self.conditions(parts, true)?,
            Expr::Binary(op, left, right) => self.binary(*op, left, right)?,
            Expr::Choice(test, one, other) => {
                let chosen = if self.eval(test)?.flag()? { one } else { other };
                self.eval(chosen)?
            }
            Expr::Let(name, value, body) => {
                let value = self.eval(value)?;
                self.names.push((name, value));
                let body = self.eval(body)?;
                self.names.pop();
                body
            }
            Expr::Closure(_) => bail!("a closure is not a value"),
            Expr::Call(name, args) => self.call(name, args)?,
            Expr::MatchesAny(target, shared) => {
                matches_any(&self.eval(target)?, shared.get(patterns)?)?
            }
            Expr::ContainsAny(target, shared) => {
                contains_any(&self.eval(target)?, shared.get(terms)?)?
            }
            Expr::FindMatch(target, shared) => {
                find_match(&self.eval(target)?, shared.get(patterns)?)?
            }
        })
    }

    fn each(&mut self, exprs: &'e [Expr]) -> Result<Vec<Value>> {
        exprs.iter().map(|expr| self.eval(expr)).collect()
    }

    fn conditions(&mut self, parts: &'e [Expr], decided: bool) -> Result<Value> {
        for part in parts {
            if self.eval(part)?.flag()? == decided {
                return Ok(Value::Bool(decided));
            }
        }
        Ok(Value::Bool(!decided))
    }

    fn binary(&mut self, op: Op, left: &'e Expr, right: &'e Expr) -> Result<Value> {
        let left = self.eval(left)?;
        if op == Op::Coalesce {
            return if left.is_nil() {
                self.eval(right)
            } else {
                Ok(left)
            };
        }
        let right = self.eval(right)?;
        let order = |wanted: &[Ordering]| -> Result<bool> {
            Ok(left
                .order(&right)?
                .is_some_and(|order| wanted.contains(&order)))
        };
        Ok(Value::Bool(match op {
            Op::Equal => left.equals(&right),
            Op::Unequal => !left.equals(&right),
            Op::Less => order(&[Ordering::Less])?,
            Op::LessOrEqual => order(&[Ordering::Less, Ordering::Equal])?,
            Op::More => order(&[Ordering::Greater])?,
            Op::MoreOrEqual => order(&[Ordering::Greater, Ordering::Equal])?,
            Op::In => right.finds(&left)?,
            Op::Contains => memchr::memmem::find(left.bytes()?, right.bytes()?).is_some(),
            Op::StartsWith => left.bytes()?.starts_with(right.bytes()?),
            Op::EndsWith => left.bytes()?.ends_with(right.bytes()?),
            Op::Matches => return matches_any(&left, &patterns(&[utf8(right.bytes()?)?])?),
            _ => return calculated(op, &left, &right),
        }))
    }

    fn closure(&mut self, name: &str, list: &'e Expr, body: &'e Expr) -> Result<Value> {
        let Expr::Closure(body) = body else {
            bail!("expected a closure");
        };
        let list = self.eval(list)?;
        let outer = self.item.take();
        let mut kept = Vec::new();
        let mut decided = None;
        for item in list.items()? {
            self.item = Some(item.clone());
            let found = self.eval(body)?;
            match name {
                "map" => kept.push(found),
                "filter" => {
                    if found.flag()? {
                        kept.push(item.clone());
                    }
                }
                _ => {
                    if found.flag()? == (name == "any") {
                        decided = Some(name == "any");
                        break;
                    }
                }
            }
        }
        self.item = outer;
        if matches!(name, "any" | "all") {
            return Ok(Value::Bool(decided.unwrap_or(name == "all")));
        }
        self.grow(kept.len())?;
        Ok(Value::List(kept.into()))
    }

    fn call(&mut self, name: &str, args: &'e [Expr]) -> Result<Value> {
        if let ("map" | "filter" | "any" | "all", [list, body]) = (name, args) {
            return self.closure(name, list, body);
        }
        let values = self.each(args)?;
        let bytes = |at: usize| values.get(at).context("a value is missing")?.bytes();
        let first = values.first().context("a value is missing")?;
        Ok(match (name, values.get(1)) {
            ("entropy", _) => Value::Float(text::entropy(bytes(0)?)),
            ("tokenRatio", _) => Value::Float(text::token_ratio(bytes(0)?)),
            ("failsTokenEfficiency", _) => Value::Bool(text::fails_token_efficiency(bytes(0)?)),
            ("setConfidence", _) => {
                let level = confidence(bytes(0)?)?;
                self.scope.confidence.replace(Some(level.to_owned()));
                Value::text(level)
            }
            ("lower", _) => Value::text(text::lower(bytes(0)?)),
            ("upper", _) => Value::text(text::upper(bytes(0)?)),
            ("trim", _) => Value::text(text::trim(bytes(0)?)),
            ("fromBase64", _) => Value::text(text::from_base64(bytes(0)?)?),
            ("len", _) => Value::Int(first.len()? as i64),
            ("int", _) => Value::Int(whole(first)?),
            ("string", _) => single(first)?,
            ("max", _) => extreme(&values, Ordering::Greater)?,
            ("min", _) => extreme(&values, Ordering::Less)?,
            ("replace", _) => {
                let times = values.get(3).map_or(Ok(-1), Value::whole)?;
                Value::text(text::replace(bytes(0)?, bytes(1)?, bytes(2)?, times))
            }
            ("split", _) => Value::List(
                text::split(bytes(0)?, bytes(1)?)
                    .into_iter()
                    .map(Value::text)
                    .collect(),
            ),
            ("join", glue) => {
                let glue = glue.map_or(Ok(&b""[..]), Value::bytes)?;
                Value::text(first.words()?.join(glue))
            }
            ("repeat", Some(times)) => {
                let times = times.whole()?;
                ensure!(
                    (0..=LARGEST as i64).contains(&times),
                    "repeat takes 0 to {LARGEST} times"
                );
                let once = bytes(0)?;
                self.grow(once.len().saturating_mul(times as usize))?;
                Value::text(once.repeat(times as usize))
            }
            ("matchesAny", Some(list)) => {
                let sources = written(list)?;
                if sources.is_empty() {
                    Value::Bool(false)
                } else {
                    matches_any(first, &patterns(&sources)?)?
                }
            }
            ("containsAny", Some(list)) => {
                let sources = written(list)?;
                if sources.is_empty() {
                    Value::Bool(false)
                } else {
                    contains_any(first, &terms(&sources)?)?
                }
            }
            ("findMatch", Some(pattern)) => find_match(first, &patterns(&written(pattern)?)?)?,
            ("startsWithAny", Some(list)) => {
                let starts = list.words()?;
                any_text(first, |text| {
                    starts.iter().any(|start| text.starts_with(start))
                })?
            }
            ("intersects", Some(list)) => {
                let wanted = list.words()?;
                any_text(first, |text| wanted.contains(&text))?
            }
            _ => bail!("unknown function {name}"),
        })
    }
}

pub fn evaluate(expr: &Expr, scope: &Scope<'_>) -> Result<bool> {
    let mut machine = Machine {
        scope,
        names: Vec::new(),
        item: None,
        used: 0,
    };
    machine.eval(expr)?.flag()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use anyhow::Result;
    use serde::Deserialize;

    use super::{Constants, Facts, Scope, Value, check_filter, evaluate, parse};
    use crate::random::Pcg;

    const RECORDED: &str = include_str!("../../tests/fixtures/betterleaks-filters.jsonl");

    impl Facts for BTreeMap<&str, Value> {
        fn get(&self, name: &str) -> Value {
            BTreeMap::get(self, name).cloned().unwrap_or(Value::Nil)
        }
    }

    #[derive(Deserialize)]
    struct Recorded {
        filter: String,
        secret: String,
        captures: Option<BTreeMap<String, String>>,
        answer: String,
        #[serde(default)]
        level: Option<String>,
    }

    fn facts(
        secret: &str,
        captures: Option<BTreeMap<String, String>>,
    ) -> BTreeMap<&'static str, Value> {
        let full = format!("key={secret}");
        let line = format!("{full};");
        let end = 6 + full.len() as i64;
        let named = captures.map(|named| {
            let named = named.into_iter();
            Arc::new(
                named
                    .map(|(name, text)| (name, Arc::from(text.as_bytes())))
                    .collect(),
            )
        });
        BTreeMap::from([
            ("secret", Value::text(secret)),
            ("match", Value::text(full)),
            ("fragment_raw", Value::text(format!("let x\n{line}\nend"))),
            ("line", Value::text(line)),
            ("rule_id", Value::text("a-rule")),
            ("description", Value::text("A rule.")),
            ("confidence", Value::text("low")),
            ("context", Value::text("")),
            ("entropy", Value::text("1.5")),
            ("captures", Value::Captures(named)),
            ("match_start_idx", Value::Int(6)),
            ("match_end_idx", Value::Int(end)),
            ("match_line_start_idx", Value::Int(6)),
            ("match_line_end_idx", Value::Int(end + 1)),
        ])
    }

    fn answered(
        filter: &str,
        finding: &dyn Facts,
        folds: bool,
    ) -> Result<(Result<bool>, Option<String>)> {
        let mut program = parse(filter)?;
        check_filter(&program)?;
        if folds {
            program = Constants::default().fold(program)?;
        }
        let path = Value::text("src/a.ts");
        let scope = Scope::new(finding, &path);
        let answer = evaluate(&program, &scope);
        Ok((answer, scope.confidence.take()))
    }

    fn failure(filter: &str, secret: &str) -> String {
        let answer = answered(filter, &facts(secret, None), true);
        format!("{:?}", answer.and_then(|(answer, _)| answer).unwrap_err())
    }

    #[test]
    fn answers_like_betterleaks() {
        for line in RECORDED.lines() {
            let recorded: Recorded = serde_json::from_str(line).unwrap();
            let finding = facts(&recorded.secret, recorded.captures);
            let (answer, level) = match answered(&recorded.filter, &finding, true) {
                Ok((Ok(answer), level)) => (answer.to_string(), level),
                Ok((Err(_), level)) => ("error".to_owned(), level),
                Err(_) => ("refused".to_owned(), None),
            };
            assert_eq!((answer, level), (recorded.answer, recorded.level), "{line}");
        }
    }

    #[test]
    fn known_values_calculated_once_give_the_same_answer() {
        for line in RECORDED.lines() {
            let recorded: Recorded = serde_json::from_str(line).unwrap();
            let finding = facts(&recorded.secret, recorded.captures);
            if let Ok((Ok(plain), _)) = answered(&recorded.filter, &finding, false) {
                let (folded, _) = answered(&recorded.filter, &finding, true).unwrap();
                assert_eq!(folded.unwrap(), plain, "{line}");
            }
        }
    }

    #[test]
    fn a_named_constant_gives_the_same_answer() {
        let finding = facts("aB3-x", None);
        for (filter, expected) in [
            (
                "let list = [\"q\", \"b3\"]; containsAny(finding.secret, list)",
                "Ok(true)",
            ),
            (
                "let list = [\"^q\", \"x$\"]; matchesAny(finding.secret, list)",
                "Ok(true)",
            ),
            (
                "let sign = \"^b\"; let same = sign; finding.secret matches same",
                "Ok(false)",
            ),
            (
                "let sign = \"[0-9]\"; findMatch(finding.secret, sign) == \"3\"",
                "Ok(true)",
            ),
            (
                "let sign = \"(\"; finding.secret matches sign",
                "Err(a regex of the filter cannot be compiled)",
            ),
            (
                "let list = [\"\"]; containsAny(finding.secret, list)",
                "Err(containsAny cannot look for \"\")",
            ),
            (
                "let list = []; containsAny(finding.secret, list)",
                "Ok(false)",
            ),
        ] {
            for folds in [false, true] {
                let (answer, _) = answered(filter, &finding, folds).unwrap();
                assert_eq!(format!("{answer:?}"), expected, "{filter}");
            }
        }
    }

    #[test]
    fn a_failure_never_repeats_the_secret() {
        for filter in [
            "int(finding.secret) > 0",
            "finding.secret matches (finding.secret + \"(\")",
            "matchesAny(\"a\", [finding.secret + \"(\"])",
            "containsAny(\"a\", [finding.secret[:0]])",
            "setConfidence(finding.secret) == \"low\"",
            "fromBase64(finding.secret) == \"\"",
            "split(finding.secret, \"-\")[2] == \"\"",
            "repeat(finding.secret, 200000) == \"\"",
            "1 % len(finding.secret[9:]) == 0",
        ] {
            let failure = failure(filter, "(hunter-2");
            assert!(!failure.contains("hunter"), "{filter}: {failure}");
        }
    }

    #[test]
    fn a_calculation_has_limits() {
        let long = "x".repeat(600_000);
        for filter in [
            "len(repeat(finding.secret, 2)) > 0",
            "len(repeat(finding.secret[:300000], 2)) + len(repeat(finding.secret[:300000], 2)) > 0",
            "len(repeat(\"\", 1000001)) == 0",
        ] {
            let failure = failure(filter, &long);
            assert!(
                failure.contains("too much memory") || failure.contains("0 to 1000000 times"),
                "{failure}"
            );
        }
        let fine = "len(repeat(finding.secret, 1)) == 600000 && repeat(\"\", 1000000) == \"\"";
        assert!(
            answered(fine, &facts(&long, None), true)
                .unwrap()
                .0
                .unwrap()
        );
    }

    struct Writer {
        rng: Pcg,
        slots: usize,
        broken: Option<usize>,
    }

    impl Writer {
        fn of(&mut self, wanted: &str, depth: usize) -> String {
            let slot = self.slots;
            self.slots += 1;
            let others: &[&str] = match wanted {
                "bool" => &["int", "float", "text", "texts"],
                "int" | "float" => &["bool", "text", "texts"],
                _ => &["bool", "int", "float"],
            };
            let kind = if self.broken == Some(slot) {
                self.rng.pick(others)
            } else {
                wanted
            };
            self.written(kind, depth)
        }

        fn written(&mut self, kind: &str, depth: usize) -> String {
            let shapes: &[&str] = match (kind, depth) {
                ("bool", 0) => &["true", "false"],
                ("bool", _) => &[
                    "($bool && $bool)",
                    "($bool or $bool)",
                    "($bool != $bool)",
                    "!$bool",
                    "($int < $int)",
                    "($float >= $int)",
                    "($text == $text)",
                    "($text < $text)",
                    "($text contains $text)",
                    "($text endsWith $text)",
                    "($text in $texts)",
                    "($texts == $texts)",
                    "containsAny($text, [\"a\", $text + \"b\"])",
                    "startsWithAny($texts, $texts)",
                    "intersects($text, $texts)",
                    "any($texts, {# == $text})",
                    "all($texts, {len(#) > $int})",
                    "($bool ? $bool : $bool)",
                    "failsTokenEfficiency($text)",
                ],
                ("int", 0) => &["0", "7", "finding.match_end_idx"],
                ("int", _) => &[
                    "($int + $int)",
                    "($int * $int)",
                    "-$int",
                    "len($text)",
                    "len($texts)",
                    "max($int, $int)",
                    "($int % 5)",
                ],
                ("float", 0) => &["0.5", "2.0"],
                ("float", _) => &[
                    "($int / $int)",
                    "($float - $int)",
                    "min($float, $float)",
                    "entropy($text)",
                    "tokenRatio($text)",
                ],
                ("text", 0) => &["\"\"", "'a-b'", "finding.secret", "attributes[\"path\"]"],
                ("text", _) => &[
                    "($text + $text)",
                    "lower($text)",
                    "trim($text)",
                    "$text[$int:]",
                    "$text[:$int]",
                    "replace($text, $text, $text)",
                    "join($texts, $text)",
                    "string(7)",
                    "(let name = $text; name + name)",
                    "(finding.captures?.host ?? $text)",
                ],
                (_, 0) => &["[\"\"]", "[\"a\", \"b\"]"],
                _ => &[
                    "[$text, $text]",
                    "split($text, $text)",
                    "map($texts, {# + $text})",
                    "filter($texts, {# != $text})",
                    "$texts[$int:]",
                ],
            };
            let mut parts = self.rng.pick(shapes).split('$');
            let mut out = parts.next().unwrap_or("").to_owned();
            for part in parts {
                let end = part
                    .find(|letter: char| !letter.is_ascii_lowercase())
                    .unwrap_or(part.len());
                out.push_str(&self.of(&part[..end], depth - 1));
                out.push_str(&part[end..]);
            }
            out
        }
    }

    #[test]
    fn a_checked_filter_never_meets_a_value_of_a_wrong_kind() {
        let written = |seed, broken| {
            let mut writer = Writer {
                rng: Pcg(seed),
                slots: 0,
                broken,
            };
            let filter = writer.of("bool", 4);
            (filter, writer.slots)
        };
        let finding = facts("aB3-x", None);
        for seed in 0..3_000 {
            let (filter, slots) = written(seed, None);
            let (answer, _) = answered(&filter, &finding, true)
                .unwrap_or_else(|error| panic!("{filter}: {error:#}"));
            if let Err(error) = answer {
                panic!("{filter}: {error}");
            }
            let broken = Pcg(seed).below(slots);
            let (filter, _) = written(seed, Some(broken));
            assert!(answered(&filter, &finding, true).is_err(), "{filter}");
        }
    }
}
