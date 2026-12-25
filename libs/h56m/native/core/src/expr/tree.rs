use std::sync::Arc;

use aho_corasick::AhoCorasick;

use super::op::Op;
use super::shared::Shared;
use super::value::Value;
use crate::pattern::Matcher;

#[derive(Debug)]
pub enum Expr {
    Constant(Value),
    Finding(String),
    Attribute(String),
    Name(String),
    Item,
    List(Vec<Self>),
    Field(Box<Self>, String),
    Key(Box<Self>, Box<Self>),
    MaybeField(Box<Self>, String),
    MaybeKey(Box<Self>, Box<Self>),
    Slice(Box<Self>, Box<Self>, Box<Self>),
    Not(Box<Self>),
    Negate(Box<Self>),
    All(Vec<Self>),
    Any(Vec<Self>),
    Binary(Op, Box<Self>, Box<Self>),
    Choice(Box<Self>, Box<Self>, Box<Self>),
    Let(String, Box<Self>, Box<Self>),
    Closure(Box<Self>),
    Call(String, Vec<Self>),
    MatchesAny(Box<Self>, Arc<Shared<Matcher>>),
    ContainsAny(Box<Self>, Arc<Shared<AhoCorasick>>),
    FindMatch(Box<Self>, Arc<Shared<Matcher>>),
}
