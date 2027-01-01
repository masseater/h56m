use crate::kind::Kind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fact {
    Secret,
    Match,
    Line,
    RuleId,
    Description,
    Confidence,
    Context,
    Fragment,
    Entropy,
    Captures,
    MatchStart,
    MatchEnd,
    MatchLineStart,
    MatchLineEnd,
}

impl Fact {
    pub(crate) const ALL: [Self; 14] = [
        Self::Secret,
        Self::Match,
        Self::Line,
        Self::RuleId,
        Self::Description,
        Self::Confidence,
        Self::Context,
        Self::Fragment,
        Self::Entropy,
        Self::Captures,
        Self::MatchStart,
        Self::MatchEnd,
        Self::MatchLineStart,
        Self::MatchLineEnd,
    ];

    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|fact| fact.name() == name)
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Secret => "secret",
            Self::Match => "match",
            Self::Line => "line",
            Self::RuleId => "rule_id",
            Self::Description => "description",
            Self::Confidence => "confidence",
            Self::Context => "context",
            Self::Fragment => "fragment_raw",
            Self::Entropy => "entropy",
            Self::Captures => "captures",
            Self::MatchStart => "match_start_idx",
            Self::MatchEnd => "match_end_idx",
            Self::MatchLineStart => "match_line_start_idx",
            Self::MatchLineEnd => "match_line_end_idx",
        }
    }

    pub(crate) const fn kind(self) -> Kind {
        match self {
            Self::Secret
            | Self::Match
            | Self::Line
            | Self::RuleId
            | Self::Description
            | Self::Confidence
            | Self::Context
            | Self::Fragment
            | Self::Entropy => Kind::Text,
            Self::Captures => Kind::Captures,
            Self::MatchStart | Self::MatchEnd | Self::MatchLineStart | Self::MatchLineEnd => {
                Kind::Int
            }
        }
    }
}
