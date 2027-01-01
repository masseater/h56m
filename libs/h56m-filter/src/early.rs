use std::collections::BTreeSet;

use anyhow::{Result, bail};
use h56m_text::decoded;

use crate::function::{Each, Function};
use crate::op::Op;
use crate::tree::Expr;
use crate::value::Value;

fn mapped(expr: Expr) -> Expr {
    match expr {
        Expr::Each(Each::Map, written, list, body) => match *list {
            Expr::Each(Each::Filter, _, list, test) => Expr::Filtered(list, test, body),
            list => Expr::Each(Each::Map, written, Box::new(list), body),
        },
        expr => expr,
    }
}

fn counted(mut args: Vec<Expr>) -> Expr {
    match args.pop() {
        Some(Expr::Each(Each::Filter, _, list, test) | Expr::Filtered(list, test, _)) => {
            Expr::Counted(list, test, usize::MAX)
        }
        other => Expr::Call(Function::Len, args.into_iter().chain(other).collect()),
    }
}

fn picked(target: Expr, key: Box<Expr>) -> Result<Expr> {
    let (list, test, map) = match (target, &*key) {
        (Expr::Each(Each::Filter, _, list, test), Expr::Constant(Value::Int(0 | -1))) => {
            (list, test, None)
        }
        (Expr::Filtered(list, test, map), Expr::Constant(Value::Int(0 | -1))) => {
            (list, test, Some(map))
        }
        (target, _) => {
            return Ok(Expr::Member {
                target: Box::new(target),
                key,
                is_maybe: false,
            });
        }
    };
    if *key == Expr::Constant(Value::Int(-1)) {
        bail!("filter(...)[-1] is not supported, write let kept = filter(...); kept[-1]");
    }
    Ok(Expr::First(list, test, map))
}

fn limit_of(op: Op, number: i64) -> Option<usize> {
    let number = usize::try_from(number).ok()?;
    match op {
        Op::More => number.checked_add(1),
        Op::MoreOrEqual => Some(number).filter(|number| *number > 0),
        Op::Less => Some(number).filter(|number| *number > 1),
        Op::LessOrEqual => number.checked_add(1).filter(|limit| *limit > 1),
        _ => None,
    }
}

fn compared(op: Op, left: Expr, right: Box<Expr>) -> Expr {
    let limit = match *right {
        Expr::Constant(Value::Int(number)) => limit_of(op, number),
        _ => None,
    };
    let left = match (left, limit) {
        (Expr::Counted(list, test, _), Some(limit)) => Expr::Counted(list, test, limit),
        (left, _) => left,
    };
    Expr::Binary(op, Box::new(left), right)
}

fn note(value: &Value, marks: &mut BTreeSet<String>) {
    match value {
        Value::Int(number) => marks.extend([(*number as f64).to_string()]),
        Value::Float(number) => marks.extend([number.to_string()]),
        Value::Text(text) => marks.extend([decoded(text).into_owned()]),
        Value::List(items) => items.iter().for_each(|item| note(item, marks)),
        Value::Nil | Value::Bool(_) | Value::Captures(_) => {}
    }
}

fn marks(list: &mut Expr) -> Result<BTreeSet<String>> {
    let mut marks = BTreeSet::new();
    list.walk(&mut |part| {
        match part {
            Expr::Constant(value) => note(value, &mut marks),
            Expr::Finding(fact) => marks.extend([fact.name().to_owned()]),
            Expr::Name(name) => marks.extend([name.clone()]),
            Expr::Call(function, _) => marks.extend([function.name().to_owned()]),
            Expr::MatchesAny(_, shared) | Expr::FindMatch(_, shared) => {
                marks.extend(shared.sources().iter().cloned());
            }
            Expr::ContainsAny(_, shared) => marks.extend(shared.sources().iter().cloned()),
            _ => {}
        }
        Ok(())
    })?;
    Ok(marks)
}

fn both(one: Expr, other: Expr, each: Each) -> Result<Vec<Expr>> {
    match (one, other) {
        (
            Expr::Each(one, written, mut list, first),
            Expr::Each(other, rewritten, mut next, second),
        ) if one == each && other == each => {
            if written == rewritten {
                let body = joined(vec![*first, *second], each)?;
                return Ok(vec![Expr::Each(each, written, list, Box::new(body))]);
            }
            if marks(&mut list)? == marks(&mut next)? {
                let name = each.name();
                bail!(
                    "{name} cannot follow {name} with a list that is nearly the same, write one \
                     list in both or let list = ...; {name}(list, ...)"
                );
            }
            Ok(vec![
                Expr::Each(one, written, list, first),
                Expr::Each(other, rewritten, next, second),
            ])
        }
        (one, other) => Ok(vec![one, other]),
    }
}

fn joined(parts: Vec<Expr>, each: Each) -> Result<Expr> {
    let mut joined: Vec<Expr> = Vec::with_capacity(parts.len());
    for part in parts {
        match joined.pop() {
            Some(first) if joined.is_empty() => joined = both(first, part, each)?,
            last => joined.extend(last.into_iter().chain([part])),
        }
    }
    Ok(match (each, joined.len()) {
        (_, 1) => joined.swap_remove(0),
        (Each::All, _) => Expr::All(joined),
        _ => Expr::Any(joined),
    })
}

pub fn end(expr: &mut Expr) -> Result<()> {
    expr.walk(&mut |expr| {
        *expr = mapped(expr.taken());
        Ok(())
    })?;
    expr.walk(&mut |expr| {
        *expr = match expr.taken() {
            Expr::Call(Function::Len, args) => counted(args),
            Expr::Member {
                target,
                key,
                is_maybe: false,
            } => picked(*target, key)?,
            Expr::Binary(op, left, right) => compared(op, *left, right),
            Expr::All(parts) => joined(parts, Each::All)?,
            Expr::Any(parts) => joined(parts, Each::Any)?,
            expr => expr,
        };
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::end;
    use crate::constants::Constants;
    use crate::parse::parse;
    use anyhow::Result;

    fn ended(source: &str) -> Result<()> {
        let mut program = parse(source)?;
        Constants::default().fold(&mut program)?;
        end(&mut program)
    }

    #[test]
    fn refuses_the_last_item_of_a_filter_that_has_no_name() {
        for source in [
            "filter(list, {# == \"a\"})[-1] == \"a\"",
            "map(filter(list, {# == \"a\"}), {# + \"b\"})[-1] == \"ab\"",
        ] {
            assert!(ended(&source.replace("-1", "0")).is_ok(), "{source}");
            let refusal = ended(source).unwrap_err().to_string();
            assert_eq!(
                refusal,
                "filter(...)[-1] is not supported, write let kept = filter(...); kept[-1]"
            );
        }
    }

    #[test]
    fn refuses_lists_that_betterleaks_takes_for_the_same() {
        let kept = "filter(list, {# != \"a\"})";
        for (one, other) in [
            (format!("map({kept}, {{# + \"1\"}})"), kept.to_owned()),
            (
                format!("map({kept}, {{# + \"1\"}})"),
                format!("map({kept}, {{# + \"2\"}})"),
            ),
            (
                format!("split({kept}[0], \"\")"),
                format!("split(map({kept}, {{# + \"1\"}})[0], \"\")"),
            ),
            ("[1000000]".to_owned(), "[1000000.0]".to_owned()),
            ("[\"1\", \"2\"]".to_owned(), "[\"2\", \"1\"]".to_owned()),
            (
                "filter(list, {# in [\"1\", \"2\"]})".to_owned(),
                "filter(list, {# in [\"2\", \"1\", \"2\"]})".to_owned(),
            ),
            (
                "filter(list, {# matches \"1|2\"})".to_owned(),
                "filter(list, {matchesAny(#, [\"1|2\"])})".to_owned(),
            ),
            (
                "filter(list, {(# != \"1\" && # != \"2\") && # != \"3\"})".to_owned(),
                "filter(list, {# != \"1\" && # != \"2\" && # != \"3\"})".to_owned(),
            ),
            (
                "split((let n = text; n + \"a\")[1:], \"\")".to_owned(),
                "split(let n = text; n + \"a\"[1:], \"\")".to_owned(),
            ),
            (
                "split((\"a-\" + text)[2:], \"\")".to_owned(),
                "split(\"a-\" + text[2:], \"\")".to_owned(),
            ),
            (
                "split((yes ? text : text)[2:], \"\")".to_owned(),
                "split(yes ? text : text[2:], \"\")".to_owned(),
            ),
        ] {
            for (each, sign) in [("any", "||"), ("all", "&&")] {
                let joined = |one: &str, other: &str| {
                    ended(&format!(
                        "{each}({one}, {{# == x}}) {sign} {each}({other}, {{# == y}})"
                    ))
                };
                for (one, other) in [(&one, &other), (&other, &one)] {
                    let refusal = joined(one, other).unwrap_err().to_string();
                    let expected = format!("{each} cannot follow {each} with a list");
                    assert!(refusal.starts_with(&expected), "{one} {other}: {refusal}");
                    assert!(joined(one, one).is_ok(), "{one}");
                }
            }
        }
    }

    #[test]
    fn lists_that_are_written_apart_stay_apart() {
        for source in [
            "any(list[:2], {# == x}) || any(list[0:2], {# == y})",
            "any(list, {# == x}) || all([0.5], {# == y})",
            "any(list, {# == x}) || yes || any([0.5], {# == y})",
        ] {
            let mut program = parse(source).unwrap();
            end(&mut program).unwrap();
            assert_eq!(program, parse(source).unwrap(), "{source}");
        }
    }
}
