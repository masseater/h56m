use std::sync::Arc;

use aho_corasick::AhoCorasick;
use anyhow::{Context as _, Result, anyhow, ensure};

use crate::function::{Each, Function};
use crate::op::Op;
use crate::shared::{Interned, Shared, intern};
use crate::tree::Expr;
use crate::value::{Value, calculated};
use h56m_pattern::Matcher;
use h56m_text as text;

pub fn patterns<S: AsRef<str>>(sources: &[S]) -> Result<Matcher> {
    Matcher::any_of(sources).map_err(|_| anyhow!("a regex of the filter cannot be compiled"))
}

fn lowered<S: AsRef<str>>(terms: &[S]) -> Result<Vec<String>> {
    let terms = terms.iter().map(|term| {
        let term = text::lower(term.as_ref().as_bytes());
        ensure!(!term.is_empty(), "containsAny cannot look for \"\"");
        Ok(term)
    });
    terms.collect()
}

pub fn terms<S: AsRef<str>>(sources: &[S]) -> Result<AhoCorasick> {
    Ok(AhoCorasick::new(lowered(sources)?)?)
}

const fn constant(expr: &Expr) -> Option<&Value> {
    match expr {
        Expr::Constant(value) => Some(value),
        _ => None,
    }
}

fn check_pattern(written: &String) -> Result<()> {
    Matcher::read(written).with_context(|| format!("invalid regex {written:?}"))?;
    Ok(())
}

fn written(value: &Value) -> Option<Vec<String>> {
    let words = value.words().ok()?;
    words
        .into_iter()
        .map(|word| String::from_utf8(word.to_vec()).ok())
        .collect()
}

fn list(items: Vec<Expr>) -> Expr {
    let values: Option<Vec<Value>> = items.iter().map(|item| constant(item).cloned()).collect();
    match values {
        Some(values) => Expr::Constant(Value::List(values.into())),
        None => Expr::List(items),
    }
}

fn computed(value: Value) -> Result<Expr> {
    let is_negative_zero =
        matches!(value, Value::Float(number) if number == 0.0 && number.is_sign_negative());
    ensure!(!is_negative_zero, "-0.0 is not supported, write 0.0");
    Ok(Expr::Constant(value))
}

fn conditions(mut parts: Vec<Expr>, decided: bool, join: fn(Vec<Expr>) -> Expr) -> Expr {
    let is = |part: &Expr, wanted: bool| matches!(part, Expr::Constant(Value::Bool(found)) if *found == wanted);
    if parts.iter().any(|part| is(part, decided)) {
        return Expr::Constant(Value::Bool(decided));
    }
    parts.retain(|part| !is(part, !decided));
    match parts.len() {
        0 => Expr::Constant(Value::Bool(!decided)),
        1 => parts.swap_remove(0),
        _ => join(parts),
    }
}

#[derive(Default)]
pub struct Constants {
    patterns: Interned<Matcher>,
    terms: Interned<AhoCorasick>,
    names: Vec<(String, Option<Vec<String>>)>,
}

impl Constants {
    fn sources(&self, expr: &Expr) -> Option<Vec<String>> {
        match expr {
            Expr::Constant(value) => written(value),
            Expr::Name(name) => {
                let mut names = self.names.iter().rev();
                names.find(|(known, _)| known == name)?.1.clone()
            }
            _ => None,
        }
    }

    pub fn fold(&mut self, expr: &mut Expr) -> Result<()> {
        if let Expr::Let(name, value, body) = expr {
            self.fold(value)?;
            self.names.push((name.clone(), self.sources(value)));
            let folded = self.fold(body);
            self.names.pop();
            return folded;
        }
        expr.inner(|part| self.fold(part))?;
        *expr = match expr.taken() {
            Expr::List(items) => list(items),
            Expr::Not(value) => match *value {
                Expr::Constant(Value::Bool(flag)) => Expr::Constant(Value::Bool(!flag)),
                value => Expr::Not(Box::new(value)),
            },
            Expr::Negate(value) => match *value {
                Expr::Constant(value) => computed(value.negated()?)?,
                value => Expr::Negate(Box::new(value)),
            },
            Expr::All(parts) => conditions(parts, false, Expr::All),
            Expr::Any(parts) => conditions(parts, true, Expr::Any),
            Expr::Binary(op, left, right) => self.binary(op, *left, *right)?,
            Expr::Each(Each::Filter, written, list, body) => match *list {
                Expr::Each(Each::Filter, _, list, first) => {
                    let both = conditions(vec![*first, *body], false, Expr::All);
                    Expr::Each(Each::Filter, written, list, Box::new(both))
                }
                list => Expr::Each(Each::Filter, written, Box::new(list), body),
            },
            Expr::Call(function, args) => self.call(function, args)?,
            expr => expr,
        };
        Ok(())
    }

    fn binary(&mut self, op: Op, left: Expr, right: Expr) -> Result<Expr> {
        if let (Some(one), Some(other)) = (constant(&left), constant(&right)) {
            let known = match (op, one, other) {
                (
                    Op::Equal,
                    Value::Int(_) | Value::Text(_) | Value::Bool(_),
                    Value::Int(_) | Value::Text(_) | Value::Bool(_),
                ) => Some(Value::Bool(one.equals(other))),
                (Op::Add | Op::Subtract | Op::Multiply | Op::Divide | Op::Remainder, _, _) => {
                    Some(calculated(op, one, other)?)
                }
                _ => None,
            };
            if let Some(known) = known {
                return computed(known);
            }
        }
        if op == Op::Matches
            && let Some(sources) = self.sources(&right)
        {
            let shared = self.pattern(sources)?;
            return Ok(Expr::MatchesAny(Box::new(left), shared));
        }
        Ok(Expr::Binary(op, Box::new(left), Box::new(right)))
    }

    fn pattern(&mut self, sources: Vec<String>) -> Result<Arc<Shared<Matcher>>> {
        intern(&mut self.patterns, sources, |sources| {
            sources.iter().try_for_each(check_pattern)
        })
    }

    fn call(&mut self, function: Function, mut args: Vec<Expr>) -> Result<Expr> {
        let last = args.get(1).filter(|_| args.len() == 2);
        let Some(sources) = last.and_then(|last| self.sources(last)) else {
            return Ok(Expr::Call(function, args));
        };
        let mut target = || Box::new(args.swap_remove(0));
        Ok(match function {
            Function::MatchesAny => Expr::MatchesAny(target(), self.pattern(sources)?),
            Function::FindMatch => Expr::FindMatch(target(), self.pattern(sources)?),
            Function::ContainsAny => {
                let shared = intern(&mut self.terms, sources, |sources| {
                    lowered(sources).map(drop)
                })?;
                Expr::ContainsAny(target(), shared)
            }
            _ => Expr::Call(function, args),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Constants;
    use crate::parse::parse;
    use crate::tree::Expr;

    fn body(source: &str) -> Expr {
        let mut program = parse(source).unwrap();
        Constants::default().fold(&mut program).unwrap();
        match program {
            Expr::Let(_, _, body) => *body,
            other => panic!("{source}: {other:?}"),
        }
    }

    #[test]
    fn compiles_the_constant_that_a_let_names_only_once() {
        for source in [
            "let list = [\"a\", \"b\"]; matchesAny(finding.secret, list)",
            "let sign = \"a\"; finding.secret matches sign",
        ] {
            assert!(matches!(body(source), Expr::MatchesAny(..)), "{source}");
        }
        let source = "let list = [\"a\", \"b\"]; containsAny(finding.secret, list)";
        assert!(matches!(body(source), Expr::ContainsAny(..)));
        let source = "let sign = \"a\"; findMatch(finding.secret, sign)";
        assert!(matches!(body(source), Expr::FindMatch(..)));
    }

    #[test]
    fn a_name_has_the_value_of_the_let_around_it() {
        let source =
            "let a = (let b = \"x\"; b); (let b = finding.secret; finding.match matches b)";
        let Expr::Let(_, _, inner) = body(source) else {
            panic!("{source}");
        };
        assert!(matches!(*inner, Expr::Binary(..)));
    }

    #[test]
    fn refuses_a_negative_zero_which_betterleaks_takes_for_the_zero_before_it() {
        for source in ["string(-0.0) == string(0.0)", "1 / (0.0 * -1) > 0"] {
            let folded = Constants::default().fold(&mut parse(source).unwrap());
            let refusal = folded.unwrap_err().to_string();
            assert_eq!(refusal, "-0.0 is not supported, write 0.0", "{source}");
        }
    }

    #[test]
    fn refuses_a_regex_or_a_term_that_it_cannot_look_for() {
        for (source, expected) in [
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
                "finding.secret matches (\"(\" + \"a\")",
                "invalid regex \"(a\"",
            ),
            (
                "let sign = \"(\"; findMatch(finding.secret, sign) == \"\"",
                "invalid regex \"(\"",
            ),
            (
                "containsAny(finding.secret, [\"a\", \"\"])",
                "containsAny cannot look for \"\"",
            ),
            (
                "let list = [\"\"]; containsAny(finding.secret, list)",
                "containsAny cannot look for \"\"",
            ),
        ] {
            let folded = Constants::default().fold(&mut parse(source).unwrap());
            let refusal = format!("{:#}", folded.unwrap_err());
            assert!(refusal.contains(expected), "{source}: {refusal}");
        }
    }
}
