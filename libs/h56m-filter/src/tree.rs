use std::sync::Arc;

use aho_corasick::AhoCorasick;

use crate::fact::Fact;
use crate::function::{Each, Function};
use crate::op::Op;
use crate::shared::Shared;
use crate::value::Value;
use anyhow::Result;
use h56m_pattern::Matcher;

#[derive(Debug)]
pub struct Mapping(pub Option<Box<Expr>>);

impl PartialEq for Mapping {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

#[derive(Debug, PartialEq)]
pub enum Expr {
    Constant(Value),
    Finding(Fact),
    Path,
    Name(String),
    Item,
    List(Vec<Self>),
    Member {
        target: Box<Self>,
        key: Box<Self>,
        is_maybe: bool,
    },
    Slice(Box<Self>, Box<Self>, Box<Self>),
    Not(Box<Self>),
    Negate(Box<Self>),
    All(Vec<Self>),
    Any(Vec<Self>),
    Binary(Op, Box<Self>, Box<Self>),
    Choice(Box<Self>, Box<Self>, Box<Self>),
    Let(String, Box<Self>, Box<Self>),
    Each(Each, Box<Self>, Box<Self>),
    Filtered(Box<Self>, Box<Self>, Mapping),
    First(Box<Self>, Box<Self>, Mapping),
    Counted(Box<Self>, Box<Self>, usize),
    Call(Function, Vec<Self>),
    MatchesAny(Box<Self>, Arc<Shared<Matcher>>),
    ContainsAny(Box<Self>, Arc<Shared<AhoCorasick>>),
    FindMatch(Box<Self>, Arc<Shared<Matcher>>),
}

impl Expr {
    pub fn walk(&mut self, visit: &mut impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        match self {
            Self::Constant(_) | Self::Finding(_) | Self::Path | Self::Name(_) | Self::Item => {}
            Self::List(parts) | Self::All(parts) | Self::Any(parts) | Self::Call(_, parts) => {
                for part in parts {
                    part.walk(visit)?;
                }
            }
            Self::Slice(one, two, three) | Self::Choice(one, two, three) => {
                one.walk(visit)?;
                two.walk(visit)?;
                three.walk(visit)?;
            }
            Self::Member {
                target: one,
                key: two,
                ..
            }
            | Self::Binary(_, one, two)
            | Self::Let(_, one, two)
            | Self::Each(_, one, two)
            | Self::Filtered(one, two, _)
            | Self::First(one, two, _)
            | Self::Counted(one, two, _) => {
                one.walk(visit)?;
                two.walk(visit)?;
            }
            Self::Not(value)
            | Self::Negate(value)
            | Self::MatchesAny(value, _)
            | Self::ContainsAny(value, _)
            | Self::FindMatch(value, _) => value.walk(visit)?,
        }
        visit(self)
    }
}
