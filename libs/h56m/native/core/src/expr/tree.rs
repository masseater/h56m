use std::sync::Arc;

use aho_corasick::AhoCorasick;

use super::constants::Shared;
use super::value::Value;
use crate::pattern::Matcher;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Or,
    And,
    Equal,
    Unequal,
    Less,
    LessOrEqual,
    More,
    MoreOrEqual,
    In,
    Contains,
    StartsWith,
    EndsWith,
    Matches,
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Coalesce,
}

impl Op {
    pub const fn sign(self) -> &'static str {
        match self {
            Self::Or => "||",
            Self::And => "&&",
            Self::Equal => "==",
            Self::Unequal => "!=",
            Self::Less => "<",
            Self::LessOrEqual => "<=",
            Self::More => ">",
            Self::MoreOrEqual => ">=",
            Self::In => "in",
            Self::Contains => "contains",
            Self::StartsWith => "startsWith",
            Self::EndsWith => "endsWith",
            Self::Matches => "matches",
            Self::Add => "+",
            Self::Subtract => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Remainder => "%",
            Self::Coalesce => "??",
        }
    }

    pub const fn orders(self) -> bool {
        matches!(
            self,
            Self::Less | Self::LessOrEqual | Self::More | Self::MoreOrEqual
        )
    }
}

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
