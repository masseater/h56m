use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use h56m_filter::Confidence;
use h56m_pattern::Matcher;
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::Value;

const DEFAULT_DECODE_DEPTH: usize = 5;

const fn default_decode_depth() -> usize {
    DEFAULT_DECODE_DEPTH
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RuleConfig {
    pub id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub regex: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub filter: String,
    #[serde(default)]
    pub prefilter: String,
    #[serde(default)]
    pub skip_report: bool,
    #[serde(default)]
    pub specificity: i64,
    #[serde(default)]
    pub value_group: usize,
    #[serde(default)]
    pub confidence: Option<Confidence>,
    #[serde(default)]
    pub components: Vec<ComponentConfig>,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentConfig {
    pub id: String,
    #[serde(default)]
    pub within: String,
    #[serde(default)]
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Config {
    #[serde(default)]
    pub filter: String,
    pub rules: Vec<Arc<RuleConfig>>,
    #[serde(default = "default_decode_depth")]
    pub max_decode_depth: usize,
}

pub struct Patterns {
    pub regex: Option<Matcher>,
    pub path: Option<Matcher>,
}

fn patterns_of(rule: &RuleConfig) -> Result<Patterns> {
    let read = |pattern: &str| {
        (!pattern.is_empty())
            .then(|| Matcher::read(pattern))
            .transpose()
            .with_context(|| format!("{}: invalid regex {pattern:?}", rule.id))
    };
    let (regex, path) = (read(&rule.regex)?, read(&rule.path)?);
    let groups = regex.as_ref().map_or(0, Matcher::group_count);
    ensure!(
        rule.value_group <= groups,
        "{}: valueGroup {} is not a capture group of the regex, write a number up to {groups}",
        rule.id,
        rule.value_group
    );
    Ok(Patterns { regex, path })
}

impl Config {
    pub fn read(value: &Value) -> Result<Self> {
        Self::deserialize(value).context("invalid h56m config")
    }

    pub fn patterns(&self) -> Result<Vec<Patterns>> {
        let mut rules = HashMap::new();
        for rule in &self.rules {
            ensure!(
                rules.insert(rule.id.as_str(), rule).is_none(),
                "duplicate rule ID {:?}",
                rule.id
            );
        }
        let read: Vec<Result<Patterns>> = self
            .rules
            .par_iter()
            .map(|rule| patterns_of(rule))
            .collect();
        let checked = self.rules.iter().zip(read).map(|(rule, patterns)| {
            if rule.regex.is_empty() && rule.path.is_empty() {
                bail!("{}: rule needs a regex or a path", rule.id);
            }
            if rule.regex.is_empty() && !rule.components.is_empty() {
                bail!("{}: path-only rules cannot declare components", rule.id);
            }
            let patterns = patterns?;
            for ComponentConfig { id, .. } in &rule.components {
                let found = rules.get(id.as_str()).filter(|_| *id != rule.id);
                let Some(component) = found else {
                    bail!("{}: unknown component rule {id:?}", rule.id);
                };
                ensure!(
                    !component.regex.is_empty(),
                    "{}: component {id:?} has no regex, write its path as the path of {}",
                    rule.id,
                    rule.id
                );
                ensure!(
                    component.components.is_empty(),
                    "{}: component {id:?} has components of its own, write them as components of {}",
                    rule.id,
                    rule.id
                );
            }
            Ok(patterns)
        });
        checked.collect()
    }
}
