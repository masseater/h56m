use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Result, bail, ensure};

use crate::op::Op;
use h56m_text as text;

type Named = BTreeMap<String, Arc<[u8]>>;

#[derive(Debug, Clone)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(Arc<[u8]>),
    List(Arc<[Self]>),
    Captures(Option<Arc<Named>>),
}

impl Value {
    pub fn text(text: impl AsRef<[u8]>) -> Self {
        Self::Text(Arc::from(text.as_ref()))
    }

    pub(crate) const fn is_nil(&self) -> bool {
        matches!(self, Self::Nil | Self::Captures(None))
    }

    pub(crate) fn flag(&self) -> Result<bool> {
        match self {
            Self::Bool(flag) => Ok(*flag),
            _ => bail!("expected true or false"),
        }
    }

    pub(crate) fn bytes(&self) -> Result<&[u8]> {
        match self {
            Self::Text(text) => Ok(text),
            _ => bail!("expected a text"),
        }
    }

    pub(crate) fn whole(&self) -> Result<i64> {
        match self {
            Self::Int(number) => Ok(*number),
            _ => bail!("expected a whole number"),
        }
    }

    fn number(&self) -> Result<f64> {
        match self {
            Self::Int(number) => Ok(*number as f64),
            Self::Float(number) => Ok(*number),
            _ => bail!("expected a number"),
        }
    }

    pub(crate) fn items(&self) -> Result<&[Self]> {
        match self {
            Self::List(items) => Ok(items),
            _ => bail!("expected a list"),
        }
    }

    pub(crate) fn words(&self) -> Result<Vec<&[u8]>> {
        match self {
            Self::Text(text) => Ok(vec![text]),
            _ => self.items()?.iter().map(Self::bytes).collect(),
        }
    }

    pub(crate) fn len(&self) -> Result<usize> {
        Ok(match self {
            Self::Text(bytes) => std::str::from_utf8(bytes)
                .map_or_else(|_| text::length(bytes), |text| text.chars().count()),
            Self::List(items) => items.len(),
            Self::Captures(named) => named.as_ref().map_or(0, |named| named.len()),
            _ => bail!("expected a text or a list"),
        })
    }

    pub(crate) fn capture(&self, name: &str) -> Result<Self> {
        let Self::Captures(named) = self else {
            bail!("expected the captures");
        };
        let found = named.as_ref().and_then(|named| named.get(name));
        Ok(Self::Text(found.map_or_default(Arc::clone)))
    }

    pub(crate) fn item(&self, key: &Self) -> Result<Self> {
        if let Self::Captures(_) = self {
            return self.capture(&text::decoded(key.bytes()?));
        }
        let (items, index) = (self.items()?, key.whole()?);
        let index = if index < 0 {
            index.saturating_add_unsigned(items.len() as u64)
        } else {
            index
        };
        match usize::try_from(index)
            .ok()
            .and_then(|index| items.get(index))
        {
            Some(item) => Ok(item.clone()),
            None => bail!("the list has no item at that place"),
        }
    }

    pub(crate) fn slice(&self, from: i64, to: i64) -> Result<Self> {
        let within = |bytes: usize| {
            let bound = |index: i64| {
                let index = if index < 0 {
                    index.saturating_add_unsigned(bytes as u64).max(0)
                } else {
                    index
                };
                usize::try_from(index).map_or(bytes, |index| index.min(bytes))
            };
            bound(from).min(bound(to))..bound(to)
        };
        if let Self::Text(text) = self {
            return Ok(Self::text(&text[within(text.len())]));
        }
        let items = self.items()?;
        Ok(Self::List(Arc::from(&items[within(items.len())])))
    }

    pub(crate) fn finds(&self, wanted: &Self) -> Result<bool> {
        if let Self::Captures(named) = self {
            let name = text::decoded(wanted.bytes()?);
            return Ok(named
                .as_ref()
                .is_some_and(|named| named.contains_key(&*name)));
        }
        Ok(self.items()?.iter().any(|item| item.equals(wanted)))
    }

    pub(crate) fn equals(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bool(one), Self::Bool(other)) => one == other,
            (Self::Int(one), Self::Int(other)) => one == other,
            (Self::Text(one), Self::Text(other)) => one == other,
            (Self::List(one), Self::List(other)) => {
                one.len() == other.len()
                    && one
                        .iter()
                        .zip(&**other)
                        .all(|(one, other)| one.equals(other))
            }
            _ if self.is_nil() || other.is_nil() => self.is_nil() && other.is_nil(),
            _ => self
                .order(other)
                .is_ok_and(|order| order == Some(Ordering::Equal)),
        }
    }

    pub(crate) fn order(&self, other: &Self) -> Result<Option<Ordering>> {
        Ok(match (self, other) {
            (Self::Text(one), Self::Text(other)) => Some(one.cmp(other)),
            (Self::Int(one), Self::Int(other)) => Some(one.cmp(other)),
            _ => self.number()?.partial_cmp(&other.number()?),
        })
    }

    pub(crate) fn negated(&self) -> Result<Self> {
        match self {
            Self::Int(number) => Ok(Self::Int(number.wrapping_neg())),
            _ => Ok(Self::Float(-self.number()?)),
        }
    }
}

pub fn calculated(op: Op, left: &Value, right: &Value) -> Result<Value> {
    Ok(match (op, left, right) {
        (Op::Add, Value::Text(left), Value::Text(right)) => {
            Value::text([&**left, &**right].concat())
        }
        (Op::Add, Value::Int(left), Value::Int(right)) => Value::Int(left.wrapping_add(*right)),
        (Op::Subtract, Value::Int(left), Value::Int(right)) => {
            Value::Int(left.wrapping_sub(*right))
        }
        (Op::Multiply, Value::Int(left), Value::Int(right)) => {
            Value::Int(left.wrapping_mul(*right))
        }
        (Op::Remainder, left, right) => {
            let (left, right) = (left.whole()?, right.whole()?);
            ensure!(right != 0, "% cannot divide by 0");
            Value::Int(left.wrapping_rem(right))
        }
        (op, left, right) => {
            let (left, right) = (left.number()?, right.number()?);
            Value::Float(match op {
                Op::Add => left + right,
                Op::Subtract => left - right,
                Op::Multiply => left * right,
                Op::Divide => left / right,
                _ => bail!("{} is not a calculation", op.sign()),
            })
        }
    })
}

pub fn confidence(level: &[u8]) -> Result<&str> {
    ["low", "medium", "high"]
        .into_iter()
        .find(|known| known.as_bytes() == level)
        .ok_or_else(|| anyhow::anyhow!("setConfidence takes low, medium or high"))
}

#[cfg(test)]
mod tests {
    use super::Value;
    use fastrand::Rng;
    use h56m_text as text;

    #[test]
    fn counts_the_letters_of_any_bytes() {
        let mut rng = Rng::with_seed(7);
        for _ in 0..2_000 {
            let mut bytes = Vec::new();
            for _ in 0..rng.usize(..40) {
                let part = rng
                    .choice(["a", "b\n", "\u{e9}", "\u{65e5}", "\u{1f600}"])
                    .unwrap();
                bytes.extend_from_slice(part.as_bytes());
            }
            let end = rng.usize(..=bytes.len());
            for cut in [&bytes[..], &bytes[..end], &bytes[end..]] {
                assert_eq!(Value::text(cut).len().unwrap(), text::length(cut));
            }
        }
    }
}
