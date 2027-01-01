use anyhow::{Result, bail};

use crate::function::{Each, Function};
use crate::op::Op;
use crate::tree::{Expr, Mapping};
use crate::value::Value;

const fn taken(expr: &mut Expr) -> Expr {
    std::mem::replace(expr, Expr::Item)
}

fn mapped(expr: Expr) -> Expr {
    match expr {
        Expr::Each(Each::Map, list, body) => match *list {
            Expr::Each(Each::Filter, list, test) => Expr::Filtered(list, test, Mapping(Some(body))),
            list => Expr::Each(Each::Map, Box::new(list), body),
        },
        expr => expr,
    }
}

fn counted(mut args: Vec<Expr>) -> Expr {
    match args.pop() {
        Some(Expr::Each(Each::Filter, list, test) | Expr::Filtered(list, test, _)) => {
            Expr::Counted(list, test, usize::MAX)
        }
        other => Expr::Call(Function::Len, args.into_iter().chain(other).collect()),
    }
}

fn picked(target: Expr, key: Box<Expr>) -> Result<Expr> {
    let (list, test, map) = match (target, &*key) {
        (Expr::Each(Each::Filter, list, test), Expr::Constant(Value::Int(0 | -1))) => {
            (list, test, Mapping(None))
        }
        (Expr::Filtered(list, test, map), Expr::Constant(Value::Int(0 | -1))) => (list, test, map),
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

fn both(one: Expr, other: Expr, each: Each) -> std::result::Result<Expr, [Expr; 2]> {
    match (one, other) {
        (Expr::Each(one, list, first), Expr::Each(other, same, second))
            if one == each && other == each && list == same =>
        {
            let body = joined(vec![*first, *second], each);
            Ok(Expr::Each(each, list, Box::new(body)))
        }
        apart => Err(apart.into()),
    }
}

fn joined(parts: Vec<Expr>, each: Each) -> Expr {
    let mut joined: Vec<Expr> = Vec::with_capacity(parts.len());
    for part in parts {
        match joined.pop() {
            Some(first) if joined.is_empty() => match both(first, part, each) {
                Ok(one) => joined.push(one),
                Err(apart) => joined.extend(apart),
            },
            last => joined.extend(last.into_iter().chain([part])),
        }
    }
    match (each, joined.len()) {
        (_, 1) => joined.swap_remove(0),
        (Each::All, _) => Expr::All(joined),
        _ => Expr::Any(joined),
    }
}

pub fn ended(mut expr: Expr) -> Result<Expr> {
    expr.walk(&mut |expr| {
        *expr = mapped(taken(expr));
        Ok(())
    })?;
    expr.walk(&mut |expr| {
        *expr = match taken(expr) {
            Expr::Call(Function::Len, args) => counted(args),
            Expr::Member {
                target,
                key,
                is_maybe: false,
            } => picked(*target, key)?,
            Expr::Binary(op, left, right) => compared(op, *left, right),
            Expr::All(parts) => joined(parts, Each::All),
            Expr::Any(parts) => joined(parts, Each::Any),
            expr => expr,
        };
        Ok(())
    })?;
    Ok(expr)
}

#[cfg(test)]
mod tests {
    use super::ended;
    use crate::constants::Constants;
    use crate::parse::parse;

    #[test]
    fn refuses_the_last_item_of_a_filter_that_has_no_name() {
        for source in [
            "filter(list, {# == \"a\"})[-1] == \"a\"",
            "map(filter(list, {# == \"a\"}), {# + \"b\"})[-1] == \"ab\"",
        ] {
            let program = parse(&source.replace("-1", "0")).unwrap();
            assert!(ended(program).is_ok(), "{source}");
            let folded = Constants::default().fold(parse(source).unwrap());
            let refusal = folded.and_then(ended).unwrap_err().to_string();
            assert_eq!(
                refusal,
                "filter(...)[-1] is not supported, write let kept = filter(...); kept[-1]"
            );
        }
    }
}
