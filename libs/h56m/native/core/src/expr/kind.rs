use std::fmt;

use super::value::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Nothing,
    Nil,
    Bool,
    Int,
    Float,
    Text,
    Captures,
    List(Box<Self>),
    Maybe(Box<Self>),
}

impl Kind {
    pub fn of(value: &Value) -> Self {
        match value {
            Value::Nil => Self::Nil,
            Value::Bool(_) => Self::Bool,
            Value::Int(_) => Self::Int,
            Value::Float(_) => Self::Float,
            Value::Text(_) => Self::Text,
            Value::List(items) => Self::list(items.first().map_or(Self::Nothing, Self::of)),
            Value::Captures(_) => Self::Captures,
        }
    }

    pub fn list(item: Self) -> Self {
        Self::List(Box::new(item))
    }

    pub fn maybe(self) -> Self {
        match self {
            Self::Nil | Self::Maybe(_) => self,
            Self::Nothing => Self::Nil,
            known => Self::Maybe(Box::new(known)),
        }
    }

    pub fn known(self) -> Self {
        match self {
            Self::Nil => Self::Nothing,
            Self::Maybe(known) => *known,
            known => known,
        }
    }

    pub fn joined(self, other: Self) -> Option<Self> {
        Some(match (self, other) {
            (one, other) if one == other => one,
            (Self::Nothing, kind) | (kind, Self::Nothing) => kind,
            (Self::Captures, _) | (_, Self::Captures) => return None,
            (Self::List(one), Self::List(other)) => Self::list(one.joined(*other)?),
            (one, other)
                if [&one, &other]
                    .iter()
                    .any(|kind| matches!(kind, Self::Nil | Self::Maybe(_))) =>
            {
                one.known().joined(other.known())?.maybe()
            }
            _ => return None,
        })
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Nothing => "nothing",
            Self::Nil => "nil",
            Self::Bool => "true or false",
            Self::Int => "a whole number",
            Self::Float => "a decimal number",
            Self::Text => "a text",
            Self::Captures => "the captures",
            Self::Maybe(known) => return write!(out, "{known} or nil"),
            Self::List(item) => match **item {
                Self::Nothing => "an empty list",
                Self::Bool => "a list of true or false",
                Self::Int => "a list of whole numbers",
                Self::Float => "a list of decimal numbers",
                Self::Text => "a list of texts",
                _ => "a list of lists or nil",
            },
        };
        out.write_str(name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Bool,
    Int,
    Number,
    Text,
    Words,
    TextOrWords,
    NumberOrText,
    Single,
    Sized,
}

impl Want {
    pub fn accepts(self, kind: &Kind) -> bool {
        let words =
            matches!(kind, Kind::List(item) if matches!(**item, Kind::Text | Kind::Nothing));
        let number = matches!(kind, Kind::Int | Kind::Float);
        *kind == Kind::Nothing
            || match self {
                Self::Bool => *kind == Kind::Bool,
                Self::Int => *kind == Kind::Int,
                Self::Number => number,
                Self::Text => *kind == Kind::Text,
                Self::Words => words,
                Self::TextOrWords => words || *kind == Kind::Text,
                Self::NumberOrText => number || *kind == Kind::Text,
                Self::Single => number || matches!(kind, Kind::Text | Kind::Bool),
                Self::Sized => matches!(kind, Kind::Text | Kind::List(_) | Kind::Captures),
            }
    }
}

impl fmt::Display for Want {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Bool => "true or false",
            Self::Int => "a whole number",
            Self::Number => "a number",
            Self::Text => "a text",
            Self::Words => "a list of texts",
            Self::TextOrWords => "a text or a list of texts",
            Self::NumberOrText => "a number or a text",
            Self::Single => "a text, a number, true or false",
            Self::Sized => "a text, a list or the captures",
        })
    }
}
