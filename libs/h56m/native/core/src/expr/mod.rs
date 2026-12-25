mod check;

use std::collections::{BTreeMap, HashMap};

use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use aho_corasick::AhoCorasick;
use anyhow::{Result, anyhow, bail};
use regex::Regex;

use crate::detector::Matcher;
use crate::text;

use check::Kind;
pub use check::{check_filter, check_prefilter};

const CONFIDENCES: [&str; 3] = ["low", "medium", "high"];
const LONGEST_REPEAT: usize = 1 << 20;

fn confidence(level: &str) -> Result<&str> {
    if CONFIDENCES.contains(&level) {
        Ok(level)
    } else {
        bail!("setConfidence takes low, medium or high")
    }
}

fn whole(value: Option<i64>) -> Result<Value> {
    value
        .map(Value::Int)
        .ok_or_else(|| anyhow!("the number is out of range"))
}

#[derive(Debug, Clone)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Arc<str>),
    List(Arc<[Self]>),
    Map(Arc<BTreeMap<String, Self>>),
    Captures(Option<Arc<BTreeMap<String, Arc<str>>>>),
}

impl Value {
    const fn is_nil(&self) -> bool {
        matches!(self, Self::Nil | Self::Captures(None))
    }
    fn truthy(&self) -> Result<bool> {
        match self {
            Self::Bool(b) => Ok(*b),
            other => bail!("expected true or false, got {}", Kind::of(other)),
        }
    }
    fn str(&self) -> Result<&str> {
        match self {
            Self::Str(s) => Ok(s),
            other => bail!("expected a text, got {}", Kind::of(other)),
        }
    }
    fn int(&self) -> Result<i64> {
        match self {
            Self::Int(i) => Ok(*i),
            Self::Float(f) => Ok(*f as i64),
            other => bail!("expected a whole number, got {}", Kind::of(other)),
        }
    }
    fn num(&self) -> Result<f64> {
        match self {
            Self::Int(i) => Ok(*i as f64),
            Self::Float(f) => Ok(*f),
            other => bail!("expected a number, got {}", Kind::of(other)),
        }
    }
    fn strings(&self) -> Option<Vec<&str>> {
        match self {
            Self::Str(s) => Some(vec![s]),
            Self::List(items) => items
                .iter()
                .map(|item| match item {
                    Self::Str(s) => Some(&**s),
                    _ => None,
                })
                .collect(),
            _ => None,
        }
    }
    pub fn string(s: &str) -> Self {
        Self::Str(Arc::from(s))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Contains,
    StartsWith,
    EndsWith,
    Matches,
    In,
    Coalesce,
}

#[derive(Debug)]
pub struct Shared<T> {
    sources: Vec<String>,
    built: OnceLock<Result<T, String>>,
}

impl<T> Shared<T> {
    fn get(&self, build: impl FnOnce(&[String]) -> Result<T>) -> Result<&T> {
        self.built
            .get_or_init(|| build(&self.sources).map_err(|error| error.to_string()))
            .as_ref()
            .map_err(|error| anyhow!("{error}"))
    }
}

type Interned<T> = HashMap<Vec<String>, Arc<Shared<T>>>;

#[derive(Default)]
pub struct Constants {
    patterns: Interned<Matcher>,
    terms: Interned<AhoCorasick>,
}

fn intern<T>(known: &mut Interned<T>, sources: Vec<String>) -> Arc<Shared<T>> {
    if let Some(shared) = known.get(&sources) {
        return Arc::clone(shared);
    }
    let shared = Arc::new(Shared {
        sources: sources.clone(),
        built: OnceLock::new(),
    });
    known.insert(sources, Arc::clone(&shared));
    shared
}

fn literals(expr: &Expr) -> Option<Vec<String>> {
    let texts = match expr {
        Expr::Lit(value) => value.strings()?,
        Expr::List(items) => items
            .iter()
            .map(|item| match item {
                Expr::Lit(Value::Str(text)) => Some(&**text),
                _ => None,
            })
            .collect::<Option<_>>()?,
        _ => return None,
    };
    (!texts.is_empty()).then(|| texts.into_iter().map(str::to_owned).collect())
}

impl Constants {
    fn boxed(&mut self, expr: Expr) -> Box<Expr> {
        Box::new(self.fold(expr))
    }

    fn each(&mut self, exprs: Vec<Expr>) -> Vec<Expr> {
        exprs.into_iter().map(|expr| self.fold(expr)).collect()
    }

    pub fn fold(&mut self, expr: Expr) -> Expr {
        match expr {
            Expr::Index(target, key) => match (*target, *key) {
                (Expr::Var(name), Expr::Lit(Value::Str(key))) if name == "finding" => {
                    Expr::Field(key.to_string())
                }
                (target, key) => Expr::Index(self.boxed(target), self.boxed(key)),
            },
            Expr::Call(name, args) => self.call(name, args),
            Expr::List(items) => Expr::List(self.each(items)),
            Expr::Map(entries) => Expr::Map(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, self.fold(value)))
                    .collect(),
            ),
            Expr::Optional(target, key) => Expr::Optional(self.boxed(*target), self.boxed(*key)),
            Expr::Slice(target, start, end) => Expr::Slice(
                self.boxed(*target),
                start.map(|bound| self.boxed(*bound)),
                end.map(|bound| self.boxed(*bound)),
            ),
            Expr::Not(value) => Expr::Not(self.boxed(*value)),
            Expr::Neg(value) => Expr::Neg(self.boxed(*value)),
            Expr::Bin(op, left, right) => Expr::Bin(op, self.boxed(*left), self.boxed(*right)),
            Expr::Cond(test, then, other) => {
                Expr::Cond(self.boxed(*test), self.boxed(*then), self.boxed(*other))
            }
            Expr::Let(name, value, body) => Expr::Let(name, self.boxed(*value), self.boxed(*body)),
            Expr::Lambda(body) => Expr::Lambda(self.boxed(*body)),
            Expr::Lit(_)
            | Expr::Var(_)
            | Expr::Hash
            | Expr::Field(_)
            | Expr::MatchesAny(..)
            | Expr::ContainsAny(..) => expr,
        }
    }

    fn call(&mut self, name: String, args: Vec<Expr>) -> Expr {
        let sources = args.get(1).and_then(literals);
        let mut args = self.each(args);
        match (name.as_str(), sources) {
            ("matchesAny", Some(sources)) if args.len() == 2 => Expr::MatchesAny(
                Box::new(args.swap_remove(0)),
                intern(&mut self.patterns, sources),
            ),
            ("containsAny", Some(sources)) if args.len() == 2 => Expr::ContainsAny(
                Box::new(args.swap_remove(0)),
                intern(&mut self.terms, sources),
            ),
            _ => Expr::Call(name, args),
        }
    }
}

#[derive(Debug)]
pub enum Expr {
    Lit(Value),
    Field(String),
    MatchesAny(Box<Self>, Arc<Shared<Matcher>>),
    ContainsAny(Box<Self>, Arc<Shared<AhoCorasick>>),
    Var(String),
    Hash,
    List(Vec<Self>),
    Map(Vec<(String, Self)>),
    Index(Box<Self>, Box<Self>),
    Optional(Box<Self>, Box<Self>),
    Slice(Box<Self>, Option<Box<Self>>, Option<Box<Self>>),
    Call(String, Vec<Self>),
    Not(Box<Self>),
    Neg(Box<Self>),
    Bin(Op, Box<Self>, Box<Self>),
    Cond(Box<Self>, Box<Self>, Box<Self>),
    Let(String, Box<Self>, Box<Self>),
    Lambda(Box<Self>),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64, bool),
    Str(String),
    Ident(String),
    Sym(&'static str),
    Hash,
    End,
}

const SYMBOLS: [&str; 28] = [
    "??", "?.", "||", "&&", "==", "!=", "<=", ">=", "..", "(", ")", "[", "]", "{", "}", ",", ":",
    ";", "?", "!", "<", ">", "+", "-", "*", "/", "%", "=",
];

fn quoted(source: &str, start: usize, quote: u8) -> Result<(String, usize)> {
    let mut s = String::new();
    let mut j = start + 1;
    loop {
        let ch = source[j..]
            .chars()
            .next()
            .ok_or_else(|| anyhow!("unterminated string"))?;
        j += ch.len_utf8();
        if ch as u32 == u32::from(quote) {
            return Ok((s, j));
        }
        if ch == '\\' {
            let esc = source[j..]
                .chars()
                .next()
                .ok_or_else(|| anyhow!("bad escape"))?;
            j += esc.len_utf8();
            s.push(match esc {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '0' => '\0',
                other => other,
            });
        } else {
            s.push(ch);
        }
    }
}

fn lex(source: &str) -> Result<Vec<Tok>> {
    let bytes = source.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if source[i..].starts_with("//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'`' {
            let end = source[i + 1..]
                .find('`')
                .ok_or_else(|| anyhow!("unterminated raw string"))?;
            out.push(Tok::Str(source[i + 1..i + 1 + end].to_owned()));
            i += end + 2;
            continue;
        }
        if c == b'"' || c == b'\'' {
            let (text, next) = quoted(source, i, c)?;
            out.push(Tok::Str(text));
            i = next;
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i;
            let mut float = false;
            while j < bytes.len()
                && (bytes[j].is_ascii_digit()
                    || (bytes[j] == b'.'
                        && !float
                        && j + 1 < bytes.len()
                        && bytes[j + 1].is_ascii_digit()))
            {
                if bytes[j] == b'.' {
                    float = true;
                }
                j += 1;
            }
            out.push(Tok::Num(source[i..j].parse()?, float));
            i = j;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            let mut j = i;
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_' || bytes[j] == b'$')
            {
                j += 1;
            }
            out.push(Tok::Ident(source[i..j].to_owned()));
            i = j;
            continue;
        }
        if c == b'#' {
            out.push(Tok::Hash);
            i += 1;
            continue;
        }
        if c == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_alphabetic() {
            out.push(Tok::Sym("."));
            i += 1;
            continue;
        }
        let sym = SYMBOLS
            .iter()
            .find(|sym| source[i..].starts_with(**sym))
            .ok_or_else(|| anyhow!("unexpected character {:?}", c as char))?;
        out.push(Tok::Sym(sym));
        i += sym.len();
    }
    out.push(Tok::End);
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos]
    }
    fn next(&mut self) -> Tok {
        let tok = self.toks[self.pos].clone();
        self.pos += 1;
        tok
    }
    fn eat(&mut self, sym: &str) -> bool {
        if matches!(self.peek(), Tok::Sym(s) if *s == sym) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn eat_word(&mut self, word: &str) -> bool {
        if matches!(self.peek(), Tok::Ident(s) if s == word) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, sym: &str) -> Result<()> {
        if self.eat(sym) {
            Ok(())
        } else {
            bail!("expected {sym}, got {:?}", self.peek())
        }
    }

    fn sequence(&mut self) -> Result<Expr> {
        if self.eat_word("let") {
            let Tok::Ident(name) = self.next() else {
                bail!("expected a name after let");
            };
            self.expect("=")?;
            let value = self.ternary()?;
            self.expect(";")?;
            let body = self.sequence()?;
            return Ok(Expr::Let(name, Box::new(value), Box::new(body)));
        }
        self.ternary()
    }

    fn ternary(&mut self) -> Result<Expr> {
        let cond = self.binary(0)?;
        if self.eat("?") {
            let then = self.ternary()?;
            self.expect(":")?;
            let other = self.ternary()?;
            return Ok(Expr::Cond(Box::new(cond), Box::new(then), Box::new(other)));
        }
        Ok(cond)
    }

    fn op_at(&self) -> Option<(Op, u8)> {
        Some(match self.peek() {
            Tok::Sym("||") => (Op::Or, 2),
            Tok::Ident(w) if w == "or" => (Op::Or, 2),
            Tok::Sym("&&") => (Op::And, 3),
            Tok::Ident(w) if w == "and" => (Op::And, 3),
            Tok::Sym("==") => (Op::Eq, 4),
            Tok::Sym("!=") => (Op::Ne, 4),
            Tok::Sym("<") => (Op::Lt, 5),
            Tok::Sym("<=") => (Op::Le, 5),
            Tok::Sym(">") => (Op::Gt, 5),
            Tok::Sym(">=") => (Op::Ge, 5),
            Tok::Ident(w) if w == "contains" => (Op::Contains, 5),
            Tok::Ident(w) if w == "startsWith" => (Op::StartsWith, 5),
            Tok::Ident(w) if w == "endsWith" => (Op::EndsWith, 5),
            Tok::Ident(w) if w == "matches" => (Op::Matches, 5),
            Tok::Ident(w) if w == "in" => (Op::In, 5),
            Tok::Sym("+") => (Op::Add, 6),
            Tok::Sym("-") => (Op::Sub, 6),
            Tok::Sym("*") => (Op::Mul, 7),
            Tok::Sym("/") => (Op::Div, 7),
            Tok::Sym("%") => (Op::Rem, 7),
            _ => return None,
        })
    }

    fn binary(&mut self, min: u8) -> Result<Expr> {
        let mut left = self.unary()?;
        while let Some((op, prec)) = self.op_at() {
            if prec <= min {
                break;
            }
            self.pos += 1;
            let right = self.binary(prec)?;
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr> {
        if self.eat("!") || self.eat_word("not") {
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        if self.eat("-") {
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        let value = self.postfix()?;
        if self.eat("??") {
            let other = self.unary()?;
            return Ok(Expr::Bin(Op::Coalesce, Box::new(value), Box::new(other)));
        }
        Ok(value)
    }

    fn field(&mut self) -> Result<Box<Expr>> {
        let Tok::Ident(name) = self.next() else {
            bail!("expected a field name");
        };
        Ok(Box::new(Expr::Lit(Value::string(&name))))
    }

    fn postfix(&mut self) -> Result<Expr> {
        let mut expr = self.primary()?;
        loop {
            if self.eat("[") {
                if self.eat(":") {
                    let end = if self.eat("]") {
                        None
                    } else {
                        let e = self.ternary()?;
                        self.expect("]")?;
                        Some(Box::new(e))
                    };
                    expr = Expr::Slice(Box::new(expr), None, end);
                    continue;
                }
                let first = self.ternary()?;
                if self.eat(":") {
                    let end = if self.eat("]") {
                        None
                    } else {
                        let e = self.ternary()?;
                        self.expect("]")?;
                        Some(Box::new(e))
                    };
                    expr = Expr::Slice(Box::new(expr), Some(Box::new(first)), end);
                } else {
                    self.expect("]")?;
                    expr = Expr::Index(Box::new(expr), Box::new(first));
                }
            } else if self.eat(".") {
                expr = Expr::Index(Box::new(expr), self.field()?);
            } else if self.eat("?.") {
                expr = Expr::Optional(Box::new(expr), self.field()?);
            } else {
                return Ok(expr);
            }
        }
    }

    fn primary(&mut self) -> Result<Expr> {
        match self.next() {
            Tok::Num(n, float) => Ok(Expr::Lit(if float {
                Value::Float(n)
            } else {
                Value::Int(n as i64)
            })),
            Tok::Str(s) => Ok(Expr::Lit(Value::string(&s))),
            Tok::Hash => Ok(Expr::Hash),
            Tok::Ident(name) => match name.as_str() {
                "true" => Ok(Expr::Lit(Value::Bool(true))),
                "false" => Ok(Expr::Lit(Value::Bool(false))),
                "nil" => Ok(Expr::Lit(Value::Nil)),
                _ if self.eat("(") => {
                    let mut args = Vec::new();
                    if !self.eat(")") {
                        loop {
                            if self.eat("{") {
                                let body = self.sequence()?;
                                self.expect("}")?;
                                args.push(Expr::Lambda(Box::new(body)));
                            } else {
                                args.push(self.sequence()?);
                            }
                            if self.eat(")") {
                                break;
                            }
                            self.expect(",")?;
                        }
                    }
                    Ok(Expr::Call(name, args))
                }
                _ => Ok(Expr::Var(name)),
            },
            Tok::Sym("(") => {
                let e = self.sequence()?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::Sym("[") => {
                let mut items = Vec::new();
                if !self.eat("]") {
                    loop {
                        if self.eat("]") {
                            break;
                        }
                        items.push(self.ternary()?);
                        if self.eat("]") {
                            break;
                        }
                        self.expect(",")?;
                    }
                }
                Ok(Expr::List(items))
            }
            Tok::Sym("{") => {
                let mut entries = Vec::new();
                if !self.eat("}") {
                    loop {
                        if self.eat("}") {
                            break;
                        }
                        let key = match self.next() {
                            Tok::Str(s) | Tok::Ident(s) => s,
                            other => bail!("bad map key {other:?}"),
                        };
                        self.expect(":")?;
                        entries.push((key, self.ternary()?));
                        if self.eat("}") {
                            break;
                        }
                        self.expect(",")?;
                    }
                }
                Ok(Expr::Map(entries))
            }
            other => bail!("unexpected token {other:?}"),
        }
    }
}

pub fn parse(source: &str) -> Result<Expr> {
    let mut parser = Parser {
        toks: lex(source)?,
        pos: 0,
    };
    let expr = parser.sequence()?;
    if parser.peek() != &Tok::End {
        bail!("trailing tokens at {:?}", parser.peek());
    }
    Ok(expr)
}

static REGEXES: LazyLock<Mutex<HashMap<String, Arc<Regex>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static TRIES: LazyLock<Mutex<HashMap<String, Arc<AhoCorasick>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn joined_pattern<S: AsRef<str>>(patterns: &[S]) -> String {
    patterns
        .iter()
        .map(|p| format!("(?:{})", text::go_regex(p.as_ref())))
        .collect::<Vec<_>>()
        .join("|")
}

fn lowered_terms<S: AsRef<str>>(terms: &[S]) -> Result<AhoCorasick> {
    Ok(AhoCorasick::new(
        terms.iter().map(|term| term.as_ref().to_lowercase()),
    )?)
}

fn joined_regex(patterns: &[&str]) -> Result<Arc<Regex>> {
    let key = patterns.join("\0");
    let mut cache = REGEXES.lock().unwrap();
    if let Some(re) = cache.get(&key) {
        return Ok(Arc::clone(re));
    }
    let re = Arc::new(
        regex::RegexBuilder::new(&joined_pattern(patterns))
            .size_limit(1 << 28)
            .build()
            .map_err(|_| anyhow!("a regex of the filter cannot be compiled"))?,
    );
    cache.insert(key, Arc::clone(&re));
    drop(cache);
    Ok(re)
}

fn trie(terms: &[&str]) -> Result<Arc<AhoCorasick>> {
    let key = terms.join("\0");
    let mut cache = TRIES.lock().unwrap();
    if let Some(t) = cache.get(&key) {
        return Ok(Arc::clone(t));
    }
    let t = Arc::new(lowered_terms(terms)?);
    cache.insert(key, Arc::clone(&t));
    Ok(t)
}

pub trait Facts {
    fn names(&self) -> &[&'static str];
    fn get(&self, name: &str) -> Value;
}

#[cfg(test)]
impl Facts for BTreeMap<&'static str, Value> {
    fn names(&self) -> &[&'static str] {
        &["captures", "match_end_idx", "secret"]
    }

    fn get(&self, name: &str) -> Value {
        Self::get(self, name).cloned().unwrap_or(Value::Nil)
    }
}

pub struct Scope<'a> {
    pub finding: &'a dyn Facts,
    pub attributes: &'a Value,
    pub confidence: std::cell::RefCell<Option<String>>,
}

struct Env<'s, 'a> {
    scope: &'s Scope<'a>,
    vars: Vec<(String, Value)>,
    hash: Option<Value>,
}

fn any_string(value: &Value, test: impl Fn(&str) -> bool) -> bool {
    value
        .strings()
        .is_some_and(|items| items.into_iter().any(test))
}

fn byte_slice(s: &str, start: i64, end: i64) -> Value {
    let len = s.len() as i64;
    let clamp = |i: i64| -> usize { (if i < 0 { len + i } else { i }).clamp(0, len) as usize };
    let (a, b) = (clamp(start), clamp(end));
    if a >= b {
        return Value::string("");
    }
    let mut a = a;
    while !s.is_char_boundary(a) {
        a += 1;
    }
    let mut b = b;
    while !s.is_char_boundary(b) {
        b -= 1;
    }
    Value::string(s.get(a..b.max(a)).unwrap_or(""))
}

fn item(target: &Value, key: &Value) -> Result<Value> {
    Ok(match (target, key) {
        (Value::Map(map), Value::Str(k)) => map.get(&**k).cloned().unwrap_or(Value::Nil),
        (Value::Captures(map), Value::Str(k)) => map
            .as_ref()
            .and_then(|map| map.get(&**k))
            .map_or_else(|| Value::string(""), |text| Value::Str(Arc::clone(text))),
        (Value::List(items), _) => {
            let len = items.len() as i64;
            let i = key.int()?;
            let i = if i < 0 { len + i } else { i };
            items
                .get(i as usize)
                .cloned()
                .ok_or_else(|| anyhow!("the list has no item {i}"))?
        }
        _ => bail!("cannot index {}", Kind::of(target)),
    })
}

fn sliced(target: &Value, start: Option<i64>, end: Option<i64>) -> Result<Value> {
    Ok(match target {
        Value::Str(s) => byte_slice(s, start.unwrap_or(0), end.unwrap_or(s.len() as i64)),
        Value::List(items) => {
            let len = items.len() as i64;
            let clamp = |i: i64| (if i < 0 { len + i } else { i }).clamp(0, len) as usize;
            let (a, b) = (clamp(start.unwrap_or(0)), clamp(end.unwrap_or(len)));
            Value::List(Arc::from(items.get(a..b).unwrap_or_default()))
        }
        _ => bail!("cannot slice {}", Kind::of(target)),
    })
}

impl Env<'_, '_> {
    fn eval(&mut self, expr: &Expr) -> Result<Value> {
        Ok(match expr {
            Expr::Lit(v) => v.clone(),
            Expr::Field(name) => self.scope.finding.get(name),
            Expr::MatchesAny(target, patterns) => {
                let target = self.eval(target)?;
                let matcher =
                    patterns.get(|sources| Matcher::from_translated(&joined_pattern(sources)))?;
                Value::Bool(any_string(&target, |s| matcher.is_match(s.as_bytes())))
            }
            Expr::ContainsAny(target, terms) => {
                let target = self.eval(target)?;
                let terms = terms.get(lowered_terms)?;
                Value::Bool(any_string(&target, |s| terms.is_match(&s.to_lowercase())))
            }
            Expr::Hash => self
                .hash
                .clone()
                .ok_or_else(|| anyhow!("# outside a closure"))?,
            Expr::Var(name) => match name.as_str() {
                "finding" => Value::Map(Arc::new(
                    self.scope
                        .finding
                        .names()
                        .iter()
                        .map(|name| ((*name).to_owned(), self.scope.finding.get(name)))
                        .collect(),
                )),
                "attributes" => self.scope.attributes.clone(),
                _ => self
                    .vars
                    .iter()
                    .rev()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.clone())
                    .ok_or_else(|| anyhow!("unknown name {name}"))?,
            },
            Expr::List(items) => {
                Value::List(items.iter().map(|e| self.eval(e)).collect::<Result<_>>()?)
            }
            Expr::Map(entries) => Value::Map(Arc::new(
                entries
                    .iter()
                    .map(|(k, e)| Ok((k.clone(), self.eval(e)?)))
                    .collect::<Result<_>>()?,
            )),
            Expr::Index(target, key) => {
                let target = self.eval(target)?;
                item(&target, &self.eval(key)?)?
            }
            Expr::Optional(target, key) => {
                let target = self.eval(target)?;
                if target.is_nil() {
                    Value::Nil
                } else {
                    item(&target, &self.eval(key)?)?
                }
            }
            Expr::Slice(target, start, end) => {
                let target = self.eval(target)?;
                let mut bound = |bound: &Option<Box<Expr>>| {
                    bound.as_ref().map(|e| self.eval(e)?.int()).transpose()
                };
                sliced(&target, bound(start)?, bound(end)?)?
            }
            Expr::Not(e) => Value::Bool(!self.eval(e)?.truthy()?),
            Expr::Neg(e) => match self.eval(e)? {
                Value::Int(i) => whole(i.checked_neg())?,
                Value::Float(f) => Value::Float(-f),
                other => bail!("cannot negate {}", Kind::of(&other)),
            },
            Expr::Cond(c, t, f) => {
                if self.eval(c)?.truthy()? {
                    self.eval(t)?
                } else {
                    self.eval(f)?
                }
            }
            Expr::Let(name, value, body) => {
                let v = self.eval(value)?;
                self.vars.push((name.clone(), v));
                let out = self.eval(body);
                self.vars.pop();
                out?
            }
            Expr::Lambda(_) => bail!("a closure is only allowed as a call argument"),
            Expr::Bin(op, l, r) => self.binary(*op, l, r)?,
            Expr::Call(name, args) => self.call(name, args)?,
        })
    }

    fn binary(&mut self, op: Op, l: &Expr, r: &Expr) -> Result<Value> {
        match op {
            Op::Or => {
                return Ok(Value::Bool(
                    self.eval(l)?.truthy()? || self.eval(r)?.truthy()?,
                ));
            }
            Op::And => {
                return Ok(Value::Bool(
                    self.eval(l)?.truthy()? && self.eval(r)?.truthy()?,
                ));
            }
            Op::Coalesce => {
                let left = self.eval(l)?;
                return if left.is_nil() {
                    self.eval(r)
                } else {
                    Ok(left)
                };
            }
            _ => {}
        }
        let a = self.eval(l)?;
        let b = self.eval(r)?;
        Ok(match op {
            Op::Eq => Value::Bool(equal(&a, &b)),
            Op::Ne => Value::Bool(!equal(&a, &b)),
            Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                let ord = match (&a, &b) {
                    (Value::Str(x), Value::Str(y)) => x.cmp(y),
                    _ => a
                        .num()?
                        .partial_cmp(&b.num()?)
                        .ok_or_else(|| anyhow!("NaN comparison"))?,
                };
                Value::Bool(match op {
                    Op::Lt => ord.is_lt(),
                    Op::Le => ord.is_le(),
                    Op::Gt => ord.is_gt(),
                    _ => ord.is_ge(),
                })
            }
            Op::Add => match (&a, &b) {
                (Value::Str(x), Value::Str(y)) => Value::string(&format!("{x}{y}")),
                (Value::Int(x), Value::Int(y)) => whole(x.checked_add(*y))?,
                _ => Value::Float(a.num()? + b.num()?),
            },
            Op::Sub => match (&a, &b) {
                (Value::Int(x), Value::Int(y)) => whole(x.checked_sub(*y))?,
                _ => Value::Float(a.num()? - b.num()?),
            },
            Op::Mul => match (&a, &b) {
                (Value::Int(x), Value::Int(y)) => whole(x.checked_mul(*y))?,
                _ => Value::Float(a.num()? * b.num()?),
            },
            Op::Div => Value::Float(a.num()? / b.num()?),
            Op::Rem => whole(a.int()?.checked_rem(b.int()?))?,
            Op::Contains => Value::Bool(a.str()?.contains(b.str()?)),
            Op::StartsWith => Value::Bool(a.str()?.starts_with(b.str()?)),
            Op::EndsWith => Value::Bool(a.str()?.ends_with(b.str()?)),
            Op::Matches => Value::Bool(joined_regex(&[b.str()?])?.is_match(a.str()?)),
            Op::In => match &b {
                Value::List(items) => Value::Bool(items.iter().any(|item| equal(item, &a))),
                Value::Map(map) => Value::Bool(map.contains_key(a.str()?)),
                Value::Captures(map) => {
                    let name = a.str()?;
                    Value::Bool(map.as_ref().is_some_and(|map| map.contains_key(name)))
                }
                _ => bail!("in expects a list or a map"),
            },
            Op::Or | Op::And | Op::Coalesce => unreachable!(),
        })
    }

    fn call_closure(&mut self, name: &str, args: &[Expr]) -> Result<Value> {
        let [list, Expr::Lambda(body)] = args else {
            bail!("{name} expects a list and a closure");
        };
        let Value::List(items) = self.eval(list)? else {
            bail!("{name} expects a list");
        };
        let saved = self.hash.take();
        let mut out = Vec::new();
        let mut verdict = name == "all";
        for item in items.iter() {
            self.hash = Some(item.clone());
            let v = self.eval(body)?;
            match name {
                "map" => out.push(v),
                "filter" => {
                    if v.truthy()? {
                        out.push(item.clone());
                    }
                }
                "any" => {
                    if v.truthy()? {
                        verdict = true;
                        break;
                    }
                }
                _ => {
                    if !v.truthy()? {
                        verdict = false;
                        break;
                    }
                }
            }
        }
        self.hash = saved;
        Ok(match name {
            "any" | "all" => Value::Bool(verdict),
            _ => Value::List(out.into()),
        })
    }

    fn call_string(name: &str, values: &[Value]) -> Result<Value> {
        let arg = |i: usize| {
            values
                .get(i)
                .ok_or_else(|| anyhow!("{name} is missing argument {i}"))
        };
        Ok(match name {
            "lower" => Value::string(&arg(0)?.str()?.to_lowercase()),
            "upper" => Value::string(&arg(0)?.str()?.to_uppercase()),
            "trim" => Value::string(arg(0)?.str()?.trim()),
            "replace" => {
                let (s, from, to) = (arg(0)?.str()?, arg(1)?.str()?, arg(2)?.str()?);
                match values.get(3) {
                    Some(times) if times.int()? >= 0 => {
                        Value::string(&s.replacen(from, to, times.int()? as usize))
                    }
                    _ => Value::string(&s.replace(from, to)),
                }
            }
            "split" => {
                let (text, separator) = (arg(0)?.str()?, arg(1)?.str()?);
                Value::List(if separator.is_empty() {
                    text.char_indices()
                        .map(|(at, char)| Value::string(&text[at..at + char.len_utf8()]))
                        .collect()
                } else {
                    text.split(separator).map(Value::string).collect()
                })
            }
            "join" => {
                let items = arg(0)?
                    .strings()
                    .ok_or_else(|| anyhow!("join expects strings"))?;
                let sep = values.get(1).map_or(Ok(""), |v| v.str())?;
                Value::string(&items.join(sep))
            }
            "repeat" => {
                let (text, times) = (arg(0)?.str()?, arg(1)?.int()?.max(0) as usize);
                if text.len().saturating_mul(times) > LONGEST_REPEAT {
                    bail!("repeat gives more than {LONGEST_REPEAT} bytes");
                }
                Value::string(&text.repeat(times))
            }
            other => bail!("unknown function {other}"),
        })
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> Result<Value> {
        if matches!(name, "map" | "filter" | "any" | "all") {
            return self.call_closure(name, args);
        }
        let values: Vec<Value> = args.iter().map(|e| self.eval(e)).collect::<Result<_>>()?;
        let arg = |i: usize| {
            values
                .get(i)
                .ok_or_else(|| anyhow!("{name} is missing argument {i}"))
        };
        Ok(match name {
            "entropy" => Value::Float(text::entropy(arg(0)?.str()?)),
            "tokenRatio" => Value::Float(text::token_ratio(arg(0)?.str()?)),
            "failsTokenEfficiency" => Value::Bool(text::fails_token_efficiency(arg(0)?.str()?)),
            "matchesAny" => {
                let Some(patterns) = arg(1)?.strings() else {
                    return Ok(Value::Bool(false));
                };
                if patterns.is_empty() {
                    return Ok(Value::Bool(false));
                }
                let re = joined_regex(&patterns)?;
                Value::Bool(any_string(arg(0)?, |s| re.is_match(s)))
            }
            "findMatch" => {
                let re = joined_regex(&[arg(1)?.str()?])?;
                Value::string(re.find(arg(0)?.str()?).map_or("", |m| m.as_str()))
            }
            "containsAny" => {
                let Some(terms) = arg(1)?.strings() else {
                    return Ok(Value::Bool(false));
                };
                if terms.is_empty() {
                    return Ok(Value::Bool(false));
                }
                let t = trie(&terms)?;
                Value::Bool(any_string(arg(0)?, |s| t.is_match(&s.to_lowercase())))
            }
            "startsWithAny" => {
                let prefixes = arg(1)?.strings().unwrap_or_default();
                Value::Bool(any_string(arg(0)?, |s| {
                    prefixes.iter().any(|p| s.starts_with(p))
                }))
            }
            "intersects" => {
                let candidates = arg(1)?.strings().unwrap_or_default();
                Value::Bool(any_string(arg(0)?, |s| candidates.contains(&s)))
            }
            "setConfidence" => {
                let level = confidence(arg(0)?.str()?)?.to_owned();
                *self.scope.confidence.borrow_mut() = Some(level.clone());
                Value::string(&level)
            }
            "len" => Value::Int(match arg(0)? {
                Value::Str(s) => s.len() as i64,
                Value::List(l) => l.len() as i64,
                Value::Map(m) => m.len() as i64,
                Value::Captures(m) => m.as_ref().map_or(0, |m| m.len() as i64),
                other => bail!("len takes a text, a list or a map, not {}", Kind::of(other)),
            }),
            "int" => Value::Int(match arg(0)? {
                Value::Str(s) => s.parse().map_err(|_| anyhow!("int takes a whole number"))?,
                number => number.int()?,
            }),
            "max" | "min" => {
                let (a, b) = (arg(0)?, arg(1)?);
                let pick_a = if name == "max" {
                    a.num()? >= b.num()?
                } else {
                    a.num()? <= b.num()?
                };
                if pick_a { a.clone() } else { b.clone() }
            }
            "fromBase64" => Value::string(&String::from_utf8_lossy(&text::from_base64(
                arg(0)?.str()?,
            )?)),
            "string" => match arg(0)? {
                Value::Str(s) => Value::Str(Arc::clone(s)),
                Value::Int(i) => Value::string(&i.to_string()),
                Value::Float(f) => Value::string(&f.to_string()),
                Value::Bool(b) => Value::string(&b.to_string()),
                other => bail!(
                    "string takes a text, a number, true or false, not {}",
                    Kind::of(other)
                ),
            },
            other => Self::call_string(other, &values)?,
        })
    }
}

fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        _ if a.is_nil() || b.is_nil() => a.is_nil() && b.is_nil(),
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => {
            a.num().ok() == b.num().ok()
        }
        _ => false,
    }
}

pub fn evaluate(expr: &Expr, scope: &Scope<'_>) -> Result<bool> {
    let mut env = Env {
        scope,
        vars: Vec::new(),
        hash: None,
    };
    env.eval(expr)?.truthy()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::{Constants, Scope, Value, evaluate, parse};

    fn result(source: &str, secret: &str) -> (anyhow::Result<bool>, Option<String>) {
        let finding = BTreeMap::from([("secret", Value::string(secret))]);
        let attributes = Value::Map(Arc::new(BTreeMap::from([(
            "path".to_owned(),
            Value::string("src/a.ts"),
        )])));
        let scope = Scope {
            finding: &finding,
            attributes: &attributes,
            confidence: RefCell::new(None),
        };
        let program = Constants::default().fold(parse(source).unwrap());
        let verdict = evaluate(&program, &scope);
        (verdict, scope.confidence.take())
    }

    fn run(source: &str, secret: &str) -> (bool, Option<String>) {
        let (verdict, level) = result(source, secret);
        (verdict.unwrap(), level)
    }

    #[test]
    fn evaluates_bindings_closures_and_string_helpers() {
        let source = r#"
            // comment
            let parts = split(finding["secret"], "-");
            len(filter(parts, {len(#) > 2})) == 2 && lower(parts[0]) == "abc"
        "#;
        assert!(run(source, "ABC-de-fgh").0);
        assert!(!run(source, "xyz-de-fgh").0);
    }

    #[test]
    fn matches_patterns_and_reads_attributes() {
        let source = r#"matchesAny(attributes["path"], [`^src/`]) and containsAny(finding.secret, ["EXAMPLE"])"#;
        assert!(run(source, "my-example-key").0);
        assert!(!run(source, "real").0);
    }

    #[test]
    fn compares_prefixes_and_suffixes() {
        let source = r#"lower(finding.secret) endsWith "-vector.upstash.io" && finding.secret startsWith "https://""#;
        assert!(run(source, "https://x-VECTOR.upstash.io").0);
        assert!(!run(source, "https://x.upstash.io").0);
        assert!(!run(source, "http://x-vector.upstash.io").0);
    }

    #[test]
    fn set_confidence_is_visible_to_the_caller() {
        let (verdict, level) = run(
            r#"entropy(finding["secret"]) > 3.0 ? setConfidence("high") == "x" : false"#,
            "aB3$kL9!qW",
        );
        assert!(!verdict);
        assert_eq!(level.as_deref(), Some("high"));
    }

    #[test]
    fn a_calculation_without_a_result_is_an_error() {
        for source in [
            "1 % 0 == 0",
            "len(finding.secret) % len(\"\") == 0",
            "9223372036854775807 + 1 > 0",
            "-9223372036854775807 - 9 < 0",
            "9223372036854775807 * 2 > 0",
            "len(repeat(finding.secret, 9223372036854775807)) > 0",
            "len(repeat(\"0123456789\", 200000)) > 0",
            "setConfidence(finding.secret) == \"\"",
        ] {
            assert!(result(source, "abc").0.is_err(), "{source}");
        }
        assert!(run("len(repeat(\"0123456789\", 1000)) == 10000", "").0);
        assert!(run("-7 % 3 == -1", "").0);
    }

    #[test]
    fn a_value_that_does_not_exist_is_an_error() {
        for source in [
            r#"split(finding.secret, "-")[3] != "test""#,
            r#"split(finding.secret, "-")[-4] != "test""#,
            r#"finding.unknown.name != "test""#,
            "len(finding.unknown) == 0",
            "!finding.unknown",
            "int(finding.secret) == 0",
        ] {
            assert!(result(source, "a-b-c").0.is_err(), "{source}");
        }
        assert!(run(r#"split(finding.secret, "-")[-3] == "a""#, "a-b-c").0);
        assert!(run("int(finding.secret) - 1 == 41", "42").0);
    }

    #[test]
    fn a_failure_never_repeats_the_secret() {
        for source in [
            "finding.secret + 1 > 0",
            "int(finding.secret) > 0",
            "!finding.secret",
            "finding.secret matches (finding.secret + \"(\")",
            "setConfidence(finding.secret) == \"low\"",
            "fromBase64(finding.secret) == \"\"",
        ] {
            let error = result(source, "hunter-2").0.unwrap_err();
            assert!(
                !format!("{error:?}").contains("hunter"),
                "{source}: {error:?}"
            );
        }
    }

    #[test]
    fn a_missing_capture_is_an_empty_text() {
        let captures = |known: Option<Value>| {
            known
                .map(|known| ("captures", known))
                .into_iter()
                .collect::<BTreeMap<_, _>>()
        };
        let attributes = Value::Map(Arc::default());
        let holds = |source: &str, finding: &BTreeMap<&'static str, Value>| {
            let scope = Scope {
                finding,
                attributes: &attributes,
                confidence: RefCell::new(None),
            };
            evaluate(&parse(source).unwrap(), &scope).unwrap()
        };
        let none = captures(Some(Value::Captures(None)));
        let host = BTreeMap::from([("host".to_owned(), Arc::from("a.example"))]);
        let some = captures(Some(Value::Captures(Some(Arc::new(host)))));
        for (source, without, with) in [
            (r#"finding.captures["host"] == "a.example""#, false, true),
            (r#"finding.captures.user == """#, true, true),
            ("finding.captures?.user == nil", true, false),
            (r#""none" == finding.captures?.user ?? "none""#, true, false),
            (r#""host" in finding.captures"#, false, true),
            ("len(finding.captures) == 1", false, true),
        ] {
            assert_eq!(holds(source, &none), without, "{source} without captures");
            assert_eq!(holds(source, &some), with, "{source} with a host");
        }
    }

    #[test]
    fn splits_and_replaces_like_go() {
        assert!(run(r#"join(split(finding.secret, ""), "|") == "a|é|b""#, "aéb").0);
        assert!(run(r#"replace(finding.secret, "a", "b", -1) == "bbb""#, "aaa").0);
        assert!(run(r#"replace(finding.secret, "a", "b", 2) == "bba""#, "aaa").0);
    }

    #[test]
    fn rejects_unknown_syntax() {
        assert!(parse("finding[").is_err());
        assert!(parse("1 @ 2").is_err());
    }
}
