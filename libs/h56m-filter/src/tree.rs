use std::sync::Arc;

use aho_corasick::AhoCorasick;

use crate::fact::Fact;
use crate::function::{Each, Function};
use crate::op::Op;
use crate::shared::Shared;
use crate::value::Value;
use h56m_pattern::Matcher;

#[derive(Debug)]
pub enum Expr {
    Constant(Value),
    Finding(Fact),
    Path,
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
    Each(Each, Box<Self>, Box<Self>),
    Call(Function, Vec<Self>),
    MatchesAny(Box<Self>, Arc<Shared<Matcher>>),
    ContainsAny(Box<Self>, Arc<Shared<AhoCorasick>>),
    FindMatch(Box<Self>, Arc<Shared<Matcher>>),
}
