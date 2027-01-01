use std::ops::Range;

use anyhow::{Context as _, Error, Result, anyhow, bail, ensure};

use crate::fact::Fact;
use crate::function::{Each, Function};
use crate::lex::{Token, tokens};
use crate::op::Op;
use crate::tree::{Expr, Written};
use crate::value::Value;

pub const FINDING: &str = "finding";
pub const ATTRIBUTES: &str = "attributes";
const PATH: &str = "path";
pub const UNSUPPORTED: [&str; 54] = [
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
const DEEPEST: usize = 100;
const RESERVED: [&str; 14] = [
    "and",
    "contains",
    "else",
    "endsWith",
    "false",
    "if",
    "in",
    "let",
    "matches",
    "nil",
    "not",
    "or",
    "startsWith",
    "true",
];

const OR: u8 = 1;
const AND: u8 = 2;
const COMPARE: u8 = 3;
const ADD: u8 = 4;
const NOT: u8 = 5;
const MULTIPLY: u8 = 6;
const NEGATE: u8 = 7;
const COALESCE: u8 = 8;

fn operator(token: &Token) -> Option<(Op, u8)> {
    let sign = match token {
        Token::Symbol(sign) => sign,
        Token::Name(word) => word.as_str(),
        _ => return None,
    };
    Some(match sign {
        "||" | "or" => (Op::Or, OR),
        "&&" | "and" => (Op::And, AND),
        "==" => (Op::Equal, COMPARE),
        "!=" => (Op::Unequal, COMPARE),
        "<" => (Op::Less, COMPARE),
        "<=" => (Op::LessOrEqual, COMPARE),
        ">" => (Op::More, COMPARE),
        ">=" => (Op::MoreOrEqual, COMPARE),
        "in" => (Op::In, COMPARE),
        "contains" => (Op::Contains, COMPARE),
        "startsWith" => (Op::StartsWith, COMPARE),
        "endsWith" => (Op::EndsWith, COMPARE),
        "matches" => (Op::Matches, COMPARE),
        "+" => (Op::Add, ADD),
        "-" => (Op::Subtract, ADD),
        "*" => (Op::Multiply, MULTIPLY),
        "/" => (Op::Divide, MULTIPLY),
        "%" => (Op::Remainder, MULTIPLY),
        "??" => (Op::Coalesce, COALESCE),
        _ => return None,
    })
}

struct Tree {
    expr: Expr,
    height: usize,
}

const fn leaf(expr: Expr) -> Tree {
    Tree { expr, height: 1 }
}

fn deeper(levels: usize) -> Result<usize> {
    ensure!(
        levels < DEEPEST,
        "an expression has at most {DEEPEST} levels"
    );
    Ok(levels + 1)
}

fn over<const N: usize>(
    parts: [Tree; N],
    build: impl FnOnce([Box<Expr>; N]) -> Expr,
) -> Result<Tree> {
    let height = deeper(parts.iter().map(|part| part.height).max().unwrap_or(0))?;
    let expr = build(parts.map(|part| Box::new(part.expr)));
    Ok(Tree { expr, height })
}

fn over_each(parts: Vec<Tree>, build: impl FnOnce(Vec<Expr>) -> Expr) -> Result<Tree> {
    let height = deeper(parts.iter().map(|part| part.height).max().unwrap_or(0))?;
    let expr = build(parts.into_iter().map(|part| part.expr).collect());
    Ok(Tree { expr, height })
}

fn input(owner: &str, name: &str) -> Option<Result<Expr>> {
    let (found, known) = match owner {
        FINDING => (
            Fact::named(name).map(Expr::Finding),
            Fact::ALL.map(Fact::name).join(", "),
        ),
        ATTRIBUTES => ((name == PATH).then_some(Expr::Path), PATH.to_owned()),
        _ => return None,
    };
    Some(found.with_context(|| format!("{owner} has no {name:?}, only {known}")))
}

fn member(target: Tree, key: Tree, is_maybe: bool) -> Result<Tree> {
    if let (Expr::Name(owner), Expr::Constant(Value::Text(name))) = (&target.expr, &key.expr)
        && let name = String::from_utf8_lossy(name)
        && let Some(found) = input(owner, &name)
    {
        ensure!(!is_maybe, "{owner} is never nil, write {owner}.{name}");
        return found.map(leaf);
    }
    over([target, key], |[target, key]| Expr::Member {
        target,
        key,
        is_maybe,
    })
}

fn chained(op: Op, left: Tree, right: Tree) -> Result<Tree> {
    let join = match op {
        Op::And => Expr::All,
        Op::Or => Expr::Any,
        _ => return over([left, right], |[left, right]| Expr::Binary(op, left, right)),
    };
    let (mut parts, height) = match (op, left.expr) {
        (Op::And, Expr::All(parts)) | (Op::Or, Expr::Any(parts)) => (parts, left.height),
        (_, first) => (vec![first], deeper(left.height)?),
    };
    parts.push(right.expr);
    Ok(Tree {
        expr: join(parts),
        height: height.max(deeper(right.height)?),
    })
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    level: usize,
    lists: Vec<Range<usize>>,
}

impl Parser {
    fn peek(&self) -> &Token {
        self.tokens.get(self.at).unwrap_or(&Token::End)
    }

    fn sees(&self, sign: &str) -> bool {
        match self.peek() {
            Token::Symbol(symbol) => *symbol == sign,
            Token::Name(word) => word == sign,
            _ => false,
        }
    }

    fn eat(&mut self, sign: &str) -> bool {
        let found = self.sees(sign);
        self.at += usize::from(found);
        found
    }

    fn unexpected(&self) -> Error {
        match self.peek() {
            Token::Symbol("|") => {
                anyhow!("the pipe | is not supported, write trim(x) for x | trim()")
            }
            Token::Symbol(sign @ (".." | "**" | "^" | "::")) => anyhow!("{sign} is not supported"),
            Token::Symbol(";") => anyhow!("; only ends the value of a let"),
            Token::Symbol("{") => {
                anyhow!(
                    "{{ only opens the closure of any, all, filter or map, a map is not supported"
                )
            }
            Token::Name(word) if word == "if" => {
                anyhow!("if is not supported, write condition ? one : other")
            }
            Token::Name(word) if word == "not" => {
                anyhow!("not only stands before a value, write !(a in b) for a not in b")
            }
            token => anyhow!("unexpected {token}"),
        }
    }

    fn expect(&mut self, sign: &str) -> Result<()> {
        if self.eat(sign) {
            Ok(())
        } else {
            Err(self.unexpected().context(format!("expected {sign}")))
        }
    }

    fn expression(&mut self) -> Result<Tree> {
        self.level = deeper(self.level)?;
        let tree = if self.eat("let") {
            self.binding()?
        } else {
            self.choice()?
        };
        self.level -= 1;
        Ok(tree)
    }

    fn binding(&mut self) -> Result<Tree> {
        let Token::Name(name) = self.peek().clone() else {
            return Err(self.unexpected().context("expected a name after let"));
        };
        ensure!(
            !RESERVED.contains(&name.as_str()),
            "let cannot take the name {name}"
        );
        self.at += 1;
        self.expect("=")?;
        let value = self.expression()?;
        self.expect(";")?;
        let body = self.expression()?;
        if self.sees(";") {
            return Err(self.unexpected());
        }
        over([value, body], |[value, body]| Expr::Let(name, value, body))
    }

    fn choice(&mut self) -> Result<Tree> {
        let test = self.binary(OR)?;
        if !self.eat("?") {
            return Ok(test);
        }
        ensure!(!self.sees(":"), "a ?: b is not supported, write a ? a : b");
        let one = self.expression()?;
        self.expect(":")?;
        let other = self.expression()?;
        over([test, one, other], |[test, one, other]| {
            Expr::Choice(test, one, other)
        })
    }

    fn binary(&mut self, weakest: u8) -> Result<Tree> {
        let mut left = self.unary()?;
        let mut last = None;
        while let Some((op, strength)) = operator(self.peek()).filter(|found| found.1 >= weakest) {
            refuse_mixture(last, op)?;
            self.at += 1;
            let right = self.binary(strength + 1)?;
            left = chained(op, left, right)?;
            last = Some(op);
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Tree> {
        let negates = self.sees("-");
        if !negates && !self.sees("!") && !self.sees("not") {
            return self.postfix();
        }
        self.at += 1;
        self.level = deeper(self.level)?;
        let value = self.binary(if negates { NEGATE } else { NOT })?;
        self.level -= 1;
        over([value], |[value]| {
            if negates {
                Expr::Negate(value)
            } else {
                Expr::Not(value)
            }
        })
    }

    fn postfix(&mut self) -> Result<Tree> {
        let bare = match self.peek() {
            Token::Int(number) => Some(Value::Int(*number)),
            Token::Float(number) => Some(Value::Float(*number)),
            Token::Name(word) => match word.as_str() {
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                "nil" => Some(Value::Nil),
                _ => None,
            },
            _ => None,
        };
        if let Some(value) = bare {
            self.at += 1;
            return Ok(leaf(Expr::Constant(value)));
        }
        let mut target = self.primary()?;
        loop {
            target = if self.eat(".") {
                self.field(target, false)?
            } else if self.eat("?.") {
                self.maybe(target)?
            } else if self.eat("[") {
                self.bracket(target)?
            } else {
                return Ok(target);
            };
        }
    }

    fn field(&mut self, target: Tree, maybe: bool) -> Result<Tree> {
        let Token::Name(name) = self.peek().clone() else {
            return Err(self.unexpected().context("expected a name"));
        };
        self.at += 1;
        ensure!(
            !self.sees("("),
            "x.{name}() is not supported, a function takes every value in its parentheses"
        );
        member(target, leaf(Expr::Constant(Value::text(name))), maybe)
    }

    fn maybe(&mut self, target: Tree) -> Result<Tree> {
        if !self.eat("[") {
            return self.field(target, true);
        }
        let key = self.expression()?;
        self.expect("]")?;
        member(target, key, true)
    }

    fn bracket(&mut self, target: Tree) -> Result<Tree> {
        if self.eat(":") {
            return self.slice(target, None);
        }
        let first = self.expression()?;
        if self.eat(":") {
            return self.slice(target, Some(first));
        }
        self.expect("]")?;
        member(target, first, false)
    }

    fn slice(&mut self, target: Tree, from: Option<Tree>) -> Result<Tree> {
        let to = (!self.sees("]")).then(|| self.expression()).transpose()?;
        self.expect("]")?;
        let bounds = [&from, &to].map(|bound| bound.as_ref().map_or(1, |bound| bound.height));
        let height = deeper(bounds.into_iter().fold(target.height, usize::max))?;
        let boxed = |bound: Option<Tree>| bound.map(|bound| Box::new(bound.expr));
        let expr = Expr::Slice(Box::new(target.expr), boxed(from), boxed(to));
        Ok(Tree { expr, height })
    }

    fn primary(&mut self) -> Result<Tree> {
        match self.peek().clone() {
            Token::Text(text) => {
                self.at += 1;
                Ok(leaf(Expr::Constant(Value::text(text))))
            }
            Token::Name(name) if !RESERVED.contains(&name.as_str()) => {
                self.at += 1;
                if !self.eat("(") {
                    return Ok(leaf(Expr::Name(name)));
                }
                if let Some(each) = Each::named(&name) {
                    return self.each(each);
                }
                let Some(function) = Function::named(&name) else {
                    ensure!(
                        !UNSUPPORTED.contains(&name.as_str()),
                        "{name} is not supported"
                    );
                    bail!("unknown function {name}");
                };
                let args = self.series(")")?;
                over_each(args, |args| Expr::Call(function, args))
            }
            Token::Symbol("#") => {
                self.at += 1;
                Ok(leaf(Expr::Item))
            }
            Token::Symbol("(") => {
                self.at += 1;
                let inner = self.expression()?;
                self.expect(")")?;
                Ok(inner)
            }
            Token::Symbol("[") => {
                self.at += 1;
                let items = self.series("]")?;
                over_each(items, Expr::List)
            }
            _ => Err(self.unexpected()),
        }
    }

    fn each(&mut self, each: Each) -> Result<Tree> {
        let name = each.name();
        let shape =
            || anyhow!("{name} takes a list and a closure, like {name}(list, {{# != \"\"}})");
        ensure!(!self.sees(")"), shape());
        let start = self.at;
        let list = self.expression()?;
        let written = self.written(start..self.at);
        ensure!(self.eat(",") && self.eat("{"), shape());
        let body = self.expression()?;
        self.expect("}")?;
        self.eat(",");
        ensure!(self.eat(")"), shape());
        over([list, body], |[list, body]| {
            Expr::Each(each, written, list, body)
        })
    }

    fn written(&mut self, list: Range<usize>) -> Written {
        let tokens = |list: &Range<usize>| &self.tokens[list.clone()];
        let known = self
            .lists
            .iter()
            .position(|known| tokens(known) == tokens(&list));
        Written(known.unwrap_or_else(|| {
            self.lists.push(list);
            self.lists.len() - 1
        }))
    }

    fn series(&mut self, close: &str) -> Result<Vec<Tree>> {
        let mut found = Vec::new();
        while !self.eat(close) {
            if !found.is_empty() {
                self.expect(",")?;
                if self.eat(close) {
                    break;
                }
            }
            found.push(self.expression()?);
        }
        Ok(found)
    }
}

fn refuse_mixture(last: Option<Op>, next: Op) -> Result<()> {
    let sign = next.sign();
    ensure!(
        last != Some(Op::Coalesce) || next == Op::Coalesce,
        "?? before {sign} needs parentheses, write (a ?? b) {sign} c"
    );
    ensure!(
        !next.orders() || !last.is_some_and(Op::orders),
        "two comparisons in a row are not supported, write a < b && b < c for a < b < c"
    );
    Ok(())
}

pub fn parse(source: &str) -> Result<Expr> {
    let mut parser = Parser {
        tokens: tokens(source)?,
        at: 0,
        level: 0,
        lists: Vec::new(),
    };
    let tree = parser.expression()?;
    if parser.peek() == &Token::End {
        Ok(tree.expr)
    } else {
        Err(parser.unexpected())
    }
}

#[cfg(test)]
mod tests {
    use super::{DEEPEST, parse};

    fn refusal(source: &str) -> String {
        format!("{:#}", parse(source).unwrap_err())
    }

    #[test]
    fn says_how_to_write_what_it_does_not_support() {
        for (source, expected) in [
            ("a | trim()", "write trim(x) for x | trim()"),
            ("1..3", ".. is not supported"),
            ("2 ** 3", "** is not supported"),
            ("2 ^ 3", "^ is not supported"),
            ("a::b", ":: is not supported"),
            ("if a { 1 } else { 2 }", "write condition ? one : other"),
            ("a not in b", "write !(a in b) for a not in b"),
            ("a ?: b", "a ?: b is not supported, write a ? a : b"),
            ("a; b", "; only ends the value of a let"),
            ("let a = let b = 1; b; a", "; only ends the value of a let"),
            ("1 < 2 < 3", "write a < b && b < c for a < b < c"),
            ("a ?? b == c", "write (a ?? b) == c"),
            ("{a: 1}", "a map is not supported"),
            ("any(a, {.b})", "unexpected ."),
            ("a.trim()", "x.trim() is not supported"),
            (
                "finding?.secret",
                "finding is never nil, write finding.secret",
            ),
            (
                "attributes?.[\"path\"]",
                "attributes is never nil, write attributes.path",
            ),
            ("let in = 1; in", "let cannot take the name in"),
            (
                "let 1 = 2; 3",
                "expected a name after let: unexpected a number",
            ),
            ("finding[", "unexpected the end"),
            ("(1", "expected ): unexpected the end"),
            ("[1 2]", "expected ,: unexpected a number"),
            ("1 2", "unexpected a number"),
            ("1 b", "unexpected b"),
            ("a.\"b\"", "expected a name: unexpected a text"),
            ("", "unexpected the end"),
        ] {
            let refusal = refusal(source);
            assert!(refusal.contains(expected), "{source}: {refusal}");
        }
    }

    #[test]
    fn an_expression_may_be_long_but_not_deep() {
        let nested = |open: &str, close: &str, levels: usize| {
            format!("{}a{}", open.repeat(levels), close.repeat(levels))
        };
        for fine in [
            vec!["a"; 20_000].join(" && "),
            vec!["a"; 20_000].join(" or "),
            format!("[{}]", vec!["a"; 20_000].join(", ")),
            format!("[{}]", vec!["-a"; 20_000].join(", ")),
            nested("(", ")", DEEPEST - 1),
            vec!["a"; DEEPEST].join(" + "),
        ] {
            assert!(parse(&fine).is_ok(), "{}", &fine[..40]);
        }
        for deep in [
            nested("(", ")", DEEPEST),
            nested("(", ")", 200_000),
            nested("[", "]", 200_000),
            nested("len(", ")", 200_000),
            nested("!", "", 200_000),
            nested("a ? b : ", "", 200_000),
            vec!["a"; DEEPEST + 1].join(" + "),
            nested("a", "[0]", DEEPEST),
        ] {
            assert_eq!(refusal(&deep), "an expression has at most 100 levels");
        }
    }
}
