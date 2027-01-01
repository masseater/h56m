use crate::kind::{Kind, Want};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Each {
    All,
    Any,
    Filter,
    Map,
}

impl Each {
    pub fn named(name: &str) -> Option<Self> {
        [Self::All, Self::Any, Self::Filter, Self::Map]
            .into_iter()
            .find(|each| each.name() == name)
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Any => "any",
            Self::Filter => "filter",
            Self::Map => "map",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Function {
    ContainsAny,
    Entropy,
    FailsTokenEfficiency,
    FindMatch,
    FromBase64,
    Int,
    Intersects,
    Join,
    Len,
    Lower,
    MatchesAny,
    Max,
    Min,
    Repeat,
    Replace,
    SetConfidence,
    Split,
    StartsWithAny,
    String,
    TokenRatio,
    Trim,
    Upper,
}

pub struct Signature {
    pub takes: &'static [Want],
    pub least: usize,
    pub gives: Option<Kind>,
}

impl Function {
    const ALL: [Self; 22] = [
        Self::ContainsAny,
        Self::Entropy,
        Self::FailsTokenEfficiency,
        Self::FindMatch,
        Self::FromBase64,
        Self::Int,
        Self::Intersects,
        Self::Join,
        Self::Len,
        Self::Lower,
        Self::MatchesAny,
        Self::Max,
        Self::Min,
        Self::Repeat,
        Self::Replace,
        Self::SetConfidence,
        Self::Split,
        Self::StartsWithAny,
        Self::String,
        Self::TokenRatio,
        Self::Trim,
        Self::Upper,
    ];

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|function| function.name() == name)
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::ContainsAny => "containsAny",
            Self::Entropy => "entropy",
            Self::FailsTokenEfficiency => "failsTokenEfficiency",
            Self::FindMatch => "findMatch",
            Self::FromBase64 => "fromBase64",
            Self::Int => "int",
            Self::Intersects => "intersects",
            Self::Join => "join",
            Self::Len => "len",
            Self::Lower => "lower",
            Self::MatchesAny => "matchesAny",
            Self::Max => "max",
            Self::Min => "min",
            Self::Repeat => "repeat",
            Self::Replace => "replace",
            Self::SetConfidence => "setConfidence",
            Self::Split => "split",
            Self::StartsWithAny => "startsWithAny",
            Self::String => "string",
            Self::TokenRatio => "tokenRatio",
            Self::Trim => "trim",
            Self::Upper => "upper",
        }
    }

    pub const fn is_for_prefilters(self) -> bool {
        !matches!(
            self,
            Self::Entropy
                | Self::FailsTokenEfficiency
                | Self::FindMatch
                | Self::Intersects
                | Self::SetConfidence
                | Self::TokenRatio
        )
    }

    pub fn signature(self) -> Signature {
        let (takes, gives): (&'static [Want], _) = match self {
            Self::Entropy | Self::TokenRatio => (&[Want::Text], Some(Kind::Float)),
            Self::FailsTokenEfficiency => (&[Want::Text], Some(Kind::Bool)),
            Self::MatchesAny | Self::ContainsAny | Self::StartsWithAny | Self::Intersects => {
                (&[Want::TextOrWords, Want::Words], Some(Kind::Bool))
            }
            Self::FindMatch => (&[Want::Text, Want::Text], Some(Kind::Text)),
            Self::SetConfidence | Self::Lower | Self::Upper | Self::Trim | Self::FromBase64 => {
                (&[Want::Text], Some(Kind::Text))
            }
            Self::Len => (&[Want::Sized], Some(Kind::Int)),
            Self::Int => (&[Want::NumberOrText], Some(Kind::Int)),
            Self::String => (&[Want::Single], Some(Kind::Text)),
            Self::Replace => (
                &[Want::Text, Want::Text, Want::Text, Want::Int],
                Some(Kind::Text),
            ),
            Self::Split => (&[Want::Text, Want::Text], Some(Kind::list(Kind::Text))),
            Self::Join => (&[Want::Words, Want::Text], Some(Kind::Text)),
            Self::Repeat => (&[Want::Text, Want::Int], Some(Kind::Text)),
            Self::Max | Self::Min => (&[Want::Number, Want::Number], None),
        };
        let least = match self {
            Self::Join | Self::Replace => takes.len() - 1,
            _ => takes.len(),
        };
        Signature {
            takes,
            least,
            gives,
        }
    }
}
