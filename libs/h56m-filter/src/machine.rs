use std::cmp::Ordering;

use anyhow::{Context, Result, anyhow, ensure};

use h56m_pattern::Matcher;
use h56m_text as text;

use crate::confidence::Confidence;
use crate::constants::{patterns, terms};
use crate::function::{Each, Function};
use crate::op::Op;
use crate::tree::Expr;
use crate::value::{Value, calculated};
use crate::{Answer, Facts};

const LARGEST: usize = 1_000_000;

struct Machine<'e, 's> {
    finding: &'s dyn Facts,
    path: &'s Value,
    confidence: Option<Confidence>,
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
        |found| Value::text(&bytes[place(found.start)..place(found.end)]),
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
            let is_within = *number >= -limit && *number < limit;
            Ok(if is_within { *number as i64 } else { i64::MIN })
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

fn extreme(one: &Value, other: &Value, wanted: Ordering) -> Result<Value> {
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
            Expr::Finding(fact) => self.finding.get(*fact),
            Expr::Path => self.path.clone(),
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
            Expr::Member {
                target,
                key,
                is_maybe,
            } => match self.eval(target)? {
                target if *is_maybe && target.is_nil() => Value::Nil,
                target => target.item(&self.eval(key)?)?,
            },
            Expr::Slice(target, from, to) => {
                let target = self.eval(target)?;
                let to = self.bound(to.as_deref(), i64::MAX)?;
                target.slice(self.bound(from.as_deref(), 0)?, to)?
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
            Expr::Each(each, _, list, body) => match each {
                Each::All => self.decided(list, body, false)?,
                Each::Any => self.decided(list, body, true)?,
                Each::Filter => self.filtered(list, body, None)?,
                Each::Map => self.mapped(list, body)?,
            },
            Expr::Filtered(list, test, map) => self.filtered(list, test, Some(map))?,
            Expr::First(list, test, map) => {
                let found = self.over(list, |machine, item| {
                    let is_wanted = machine.eval(test)?.flag()?;
                    is_wanted
                        .then(|| machine.shown(item, map.as_deref()))
                        .transpose()
                })?;
                found.context("the list has no item at that place")?
            }
            Expr::Counted(list, test, limit) => {
                let mut count = 0;
                self.over(list, |machine, _| {
                    count += usize::from(machine.eval(test)?.flag()?);
                    Ok((count == *limit).then_some(()))
                })?;
                Value::Int(count as i64)
            }
            Expr::Call(function, args) => self.call(*function, args)?,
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

    fn bound(&mut self, bound: Option<&'e Expr>, open: i64) -> Result<i64> {
        bound.map_or(Ok(open), |bound| self.eval(bound)?.whole())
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

    fn over<T>(
        &mut self,
        list: &'e Expr,
        mut visit: impl FnMut(&mut Self, &Value) -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        let list = self.eval(list)?;
        let outer = self.item.take();
        let mut found = None;
        for item in list.items()? {
            self.item = Some(item.clone());
            found = visit(self, item)?;
            if found.is_some() {
                break;
            }
        }
        self.item = outer;
        Ok(found)
    }

    fn shown(&mut self, item: &Value, map: Option<&'e Expr>) -> Result<Value> {
        map.map_or_else(|| Ok(item.clone()), |map| self.eval(map))
    }

    fn decided(&mut self, list: &'e Expr, body: &'e Expr, wanted: bool) -> Result<Value> {
        let found = self.over(list, |machine, _| {
            Ok((machine.eval(body)?.flag()? == wanted).then_some(wanted))
        })?;
        Ok(Value::Bool(found.unwrap_or(!wanted)))
    }

    fn mapped(&mut self, list: &'e Expr, body: &'e Expr) -> Result<Value> {
        let mut all = Vec::new();
        self.over(list, |machine, _| -> Result<Option<()>> {
            all.push(machine.eval(body)?);
            Ok(None)
        })?;
        self.grow(all.len())?;
        Ok(Value::List(all.into()))
    }

    fn filtered(&mut self, list: &'e Expr, test: &'e Expr, map: Option<&'e Expr>) -> Result<Value> {
        let mut kept = Vec::new();
        self.over(list, |machine, item| -> Result<Option<()>> {
            if machine.eval(test)?.flag()? {
                kept.push(machine.shown(item, map)?);
            }
            Ok(None)
        })?;
        self.grow(kept.len())?;
        Ok(Value::List(kept.into()))
    }

    fn call(&mut self, function: Function, args: &'e [Expr]) -> Result<Value> {
        let values = self.each(args)?;
        let value = |at: usize| values.get(at).context("a value is missing");
        let bytes = |at: usize| value(at)?.bytes();
        let first = value(0)?;
        Ok(match function {
            Function::Entropy => Value::Float(text::entropy(bytes(0)?)),
            Function::TokenRatio => Value::Float(text::token_ratio(bytes(0)?)),
            Function::FailsTokenEfficiency => Value::Bool(text::fails_token_efficiency(bytes(0)?)),
            Function::SetConfidence => {
                let confidence = Confidence::named(bytes(0)?)?;
                self.confidence = Some(confidence);
                Value::text(confidence.name())
            }
            Function::Lower => Value::text(text::lower(bytes(0)?)),
            Function::Upper => Value::text(text::upper(bytes(0)?)),
            Function::Trim => Value::text(text::trim(bytes(0)?)),
            Function::FromBase64 => Value::text(text::from_base64(bytes(0)?)?),
            Function::Len => Value::Int(first.len()? as i64),
            Function::Int => Value::Int(whole(first)?),
            Function::String => single(first)?,
            Function::Max => extreme(first, value(1)?, Ordering::Greater)?,
            Function::Min => extreme(first, value(1)?, Ordering::Less)?,
            Function::Replace => {
                let times = values.get(3).map_or(Ok(-1), Value::whole)?;
                Value::text(text::replace(bytes(0)?, bytes(1)?, bytes(2)?, times))
            }
            Function::Split => Value::List(
                text::split(bytes(0)?, bytes(1)?)
                    .into_iter()
                    .map(Value::text)
                    .collect(),
            ),
            Function::Join => {
                let glue = values.get(1).map_or(Ok(&b""[..]), Value::bytes)?;
                Value::text(first.words()?.join(glue))
            }
            Function::Repeat => {
                let times = value(1)?.whole()?;
                ensure!(
                    (0..=LARGEST as i64).contains(&times),
                    "repeat takes 0 to {LARGEST} times"
                );
                let once = bytes(0)?;
                self.grow(once.len().saturating_mul(times as usize))?;
                Value::text(once.repeat(times as usize))
            }
            Function::MatchesAny => matches_any(first, &patterns(&written(value(1)?)?)?)?,
            Function::ContainsAny => contains_any(first, &terms(&written(value(1)?)?)?)?,
            Function::FindMatch => find_match(first, &patterns(&written(value(1)?)?)?)?,
            Function::StartsWithAny => {
                let starts = value(1)?.words()?;
                any_text(first, |text| {
                    starts.iter().any(|start| text.starts_with(start))
                })?
            }
            Function::Intersects => {
                let wanted = value(1)?.words()?;
                any_text(first, |text| wanted.contains(&text))?
            }
        })
    }
}

pub fn evaluate(expr: &Expr, finding: &dyn Facts, path: &Value) -> Answer {
    let mut machine = Machine {
        finding,
        path,
        confidence: None,
        names: Vec::new(),
        item: None,
        used: 0,
    };
    Answer {
        skips: machine.eval(expr).and_then(|value| value.flag()),
        confidence: machine.confidence,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use anyhow::Result;
    use fastrand::Rng;
    use serde::Deserialize;

    use super::{Confidence, Facts, Value, evaluate};
    use crate::check::check_filter;
    use crate::constants::Constants;
    use crate::early::end;
    use crate::fact::Fact;
    use crate::parse::parse;
    use crate::tree::Expr;

    const RECORDED: &str = include_str!("../tests/fixtures/betterleaks-filters.jsonl");

    impl Facts for BTreeMap<&str, Value> {
        fn get(&self, fact: Fact) -> Value {
            self[fact.name()].clone()
        }
    }

    #[derive(Deserialize)]
    struct Recorded {
        filter: String,
        secret: String,
        captures: Option<BTreeMap<String, String>>,
        answer: String,
        #[serde(default)]
        level: Option<Confidence>,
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

    type Prepare = fn(&mut Expr) -> Result<()>;

    const AS_WRITTEN: Prepare = |_| Ok(());

    fn folded(program: &mut Expr) -> Result<()> {
        Constants::default().fold(program)
    }

    fn compiled(program: &mut Expr) -> Result<()> {
        folded(program)?;
        end(program)
    }

    fn answered(
        filter: &str,
        finding: &dyn Facts,
        prepare: Prepare,
    ) -> Result<(Result<bool>, Option<Confidence>)> {
        let mut program = parse(filter)?;
        check_filter(&program)?;
        prepare(&mut program)?;
        let path = Value::text("src/a.ts");
        let answer = evaluate(&program, finding, &path);
        Ok((answer.skips, answer.confidence))
    }

    fn failure(filter: &str, secret: &str) -> String {
        let answer = answered(filter, &facts(secret, None), compiled);
        format!("{:?}", answer.and_then(|(answer, _)| answer).unwrap_err())
    }

    #[test]
    fn answers_like_betterleaks() {
        for line in RECORDED.lines() {
            let recorded: Recorded = serde_json::from_str(line).unwrap();
            let finding = facts(&recorded.secret, recorded.captures);
            let (answer, level) = match answered(&recorded.filter, &finding, compiled) {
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
            if let Ok((Ok(plain), _)) = answered(&recorded.filter, &finding, AS_WRITTEN) {
                let (known, _) = answered(&recorded.filter, &finding, folded).unwrap();
                assert_eq!(known.unwrap(), plain, "{line}");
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
                "let list = []; containsAny(finding.secret, list)",
                "Ok(false)",
            ),
        ] {
            for prepare in [AS_WRITTEN, folded, compiled] {
                let (answer, _) = answered(filter, &finding, prepare).unwrap();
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
            answered(fine, &facts(&long, None), compiled)
                .unwrap()
                .0
                .unwrap()
        );
    }

    struct Writer {
        rng: Rng,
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
                self.rng.choice(others).unwrap()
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
            let mut parts = self.rng.choice(shapes).unwrap().split('$');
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
                rng: Rng::with_seed(seed),
                slots: 0,
                broken,
            };
            let filter = writer.of("bool", 4);
            (filter, writer.slots)
        };
        let finding = facts("aB3-x", None);
        for seed in 0..3_000 {
            let (filter, slots) = written(seed, None);
            let (answer, _) = answered(&filter, &finding, compiled)
                .unwrap_or_else(|error| panic!("{filter}: {error:#}"));
            if let Err(error) = answer {
                panic!("{filter}: {error}");
            }
            let broken = Rng::with_seed(seed).usize(..slots);
            let (filter, _) = written(seed, Some(broken));
            assert!(answered(&filter, &finding, compiled).is_err(), "{filter}");
        }
    }
}
