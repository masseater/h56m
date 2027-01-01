use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

impl Confidence {
    pub(crate) fn named(name: &[u8]) -> Result<Self> {
        [Self::Low, Self::Medium, Self::High]
            .into_iter()
            .find(|known| known.name().as_bytes() == name)
            .context("setConfidence takes low, medium or high")
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}
