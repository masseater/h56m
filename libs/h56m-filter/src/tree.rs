use std::sync::Arc;

use aho_corasick::AhoCorasick;

use crate::fact::Fact;
use crate::function::{Each, Function};
use crate::op::Op;
use crate::shared::Shared;
use crate::value::Value;
use anyhow::Result;
use h56m_pattern::Matcher;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Written(pub usize);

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
    Slice(Box<Self>, Option<Box<Self>>, Option<Box<Self>>),
    Not(Box<Self>),
    Negate(Box<Self>),
    All(Vec<Self>),
    Any(Vec<Self>),
    Binary(Op, Box<Self>, Box<Self>),
    Choice(Box<Self>, Box<Self>, Box<Self>),
    Let(String, Box<Self>, Box<Self>),
    Each(Each, Written, Box<Self>, Box<Self>),
    Filtered(Box<Self>, Box<Self>, Box<Self>),
    First(Box<Self>, Box<Self>, Option<Box<Self>>),
    Counted(Box<Self>, Box<Self>, usize),
    Call(Function, Vec<Self>),
    MatchesAny(Box<Self>, Arc<Shared<Matcher>>),
    ContainsAny(Box<Self>, Arc<Shared<AhoCorasick>>),
    FindMatch(Box<Self>, Arc<Shared<Matcher>>),
}

impl Expr {
    pub const fn taken(&mut self) -> Self {
        std::mem::replace(self, Self::Item)
    }

    pub fn inner(&mut self, mut visit: impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        match self {
            Self::Constant(_) | Self::Finding(_) | Self::Path | Self::Name(_) | Self::Item => {
                Ok(())
            }
            Self::List(parts) | Self::All(parts) | Self::Any(parts) | Self::Call(_, parts) => {
                parts.iter_mut().try_for_each(visit)
            }
            Self::Slice(target, from, to) => {
                visit(target)?;
                let bounds = [from, to].into_iter().flatten();
                bounds.map(Box::as_mut).try_for_each(visit)
            }
            Self::Choice(one, two, three) => {
                visit(one)?;
                visit(two)?;
                visit(three)
            }
            Self::Member {
                target: one,
                key: two,
                ..
            }
            | Self::Binary(_, one, two)
            | Self::Let(_, one, two)
            | Self::Each(.., one, two)
            | Self::Filtered(one, two, _)
            | Self::First(one, two, _)
            | Self::Counted(one, two, _) => {
                visit(one)?;
                visit(two)
            }
            Self::Not(value)
            | Self::Negate(value)
            | Self::MatchesAny(value, _)
            | Self::ContainsAny(value, _)
            | Self::FindMatch(value, _) => visit(value),
        }
    }

    pub fn walk(&mut self, visit: &mut impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        self.inner(|part| part.walk(visit))?;
        visit(self)
    }
}
