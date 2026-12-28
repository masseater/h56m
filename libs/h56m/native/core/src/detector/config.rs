use std::any::type_name;
use std::collections::HashSet;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use regex_syntax::hir::Hir;
use serde::de::value::MapAccessDeserializer;
use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::pattern;

const MAX_EXTEND_DEPTH: usize = 2;
const DEFAULT_DECODE_DEPTH: usize = 5;

struct Object<T>(T);

struct ObjectVisitor<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
    type Value = Object<T>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = type_name::<T>();
        write!(f, "struct {}", path.rsplit("::").next().unwrap_or(path))
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        T::deserialize(MapAccessDeserializer::new(map)).map(Object)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    Object::deserialize(deserializer).map(|Object(value)| value)
}

fn objects<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    let objects = Vec::<Object<T>>::deserialize(deserializer)?;
    Ok(objects.into_iter().map(|Object(value)| value).collect())
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Raw {
    #[serde(default, rename = "title")]
    _title: IgnoredAny,
    #[serde(default, rename = "description")]
    _description: IgnoredAny,
    #[serde(default, rename = "minVersion")]
    _min_version: IgnoredAny,
    #[serde(default)]
    prefilter: String,
    #[serde(default)]
    filter: String,
    #[serde(default, deserialize_with = "objects")]
    rules: Vec<RuleConfig>,
    #[serde(default)]
    max_decode_depth: Option<usize>,
    #[serde(default, deserialize_with = "object")]
    extend: Extend,
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Extend {
    #[serde(default)]
    path: String,
    #[serde(default)]
    use_default: bool,
    #[serde(default)]
    disabled_rules: Vec<String>,
}

#[derive(Debug, PartialEq, Deserialize)]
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
    pub confidence: String,
    #[serde(default, deserialize_with = "objects")]
    pub components: Vec<ComponentConfig>,
    #[serde(default, rename = "tags")]
    _tags: IgnoredAny,
    #[serde(default, rename = "validate")]
    _validate: IgnoredAny,
    #[serde(default, rename = "analyze")]
    _analyze: IgnoredAny,
    #[serde(default, rename = "revoke")]
    _revoke: IgnoredAny,
    #[serde(default, rename = "tests")]
    _tests: IgnoredAny,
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

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub prefilter: String,
    pub filter: String,
    pub rules: Vec<Arc<RuleConfig>>,
    pub max_decode_depth: usize,
}

pub struct Patterns {
    pub regex: Option<Hir>,
    pub path: Option<Hir>,
}

fn joined(base: String, current: String) -> String {
    match (base.trim().is_empty(), current.trim().is_empty()) {
        (true, _) => current,
        (_, true) => base,
        _ => format!("(\n{}\n) || (\n{}\n)", base.trim(), current.trim()),
    }
}

fn resolve(mut raw: Raw, depth: usize) -> Result<Raw> {
    let mut ids = HashSet::new();
    for rule in &raw.rules {
        if !ids.insert(rule.id.as_str()) {
            bail!("duplicate rule ID {:?}", rule.id);
        }
    }
    if raw.extend.use_default {
        bail!(
            "h56m has no built-in rules; extend a preset file with extend.path instead of useDefault"
        );
    }
    if raw.extend.path.is_empty() {
        return Ok(raw);
    }
    if depth >= MAX_EXTEND_DEPTH {
        bail!("config extension exceeds maximum depth of {MAX_EXTEND_DEPTH}");
    }
    let path = std::mem::take(&mut raw.extend.path);
    let source =
        std::fs::read_to_string(&path).with_context(|| format!("load extended config {path:?}"))?;
    let base: Raw =
        toml::from_str(&source).with_context(|| format!("load extended config {path:?}"))?;
    let base =
        resolve(base, depth + 1).with_context(|| format!("load extended config {path:?}"))?;
    ids.extend(raw.extend.disabled_rules.iter().map(String::as_str));
    let mut added = base.rules;
    added.retain(|rule| !ids.contains(rule.id.as_str()));
    raw.rules.extend(added);
    raw.rules.sort_by(|a, b| a.id.cmp(&b.id));
    raw.prefilter = joined(base.prefilter, raw.prefilter);
    raw.filter = joined(base.filter, raw.filter);
    raw.max_decode_depth = raw.max_decode_depth.or(base.max_decode_depth);
    Ok(raw)
}

fn patterns_of(rule: &RuleConfig) -> Result<Patterns> {
    let read = |pattern: &str| {
        (!pattern.is_empty())
            .then(|| pattern::read(pattern))
            .transpose()
            .with_context(|| format!("{}: invalid regex {pattern:?}", rule.id))
    };
    let (regex, path) = (read(&rule.regex)?, read(&rule.path)?);
    let groups = regex
        .as_ref()
        .map_or(0, |regex| regex.properties().explicit_captures_len());
    if rule.value_group > groups {
        bail!(
            "{}: valueGroup {} is not a capture group of the regex, write a number up to {groups}",
            rule.id,
            rule.value_group
        );
    }
    Ok(Patterns { regex, path })
}

impl Config {
    pub fn read(value: &Value) -> Result<Self> {
        let raw = object(value).context("invalid h56m config")?;
        let raw = resolve(raw, 0)?;
        let rules = raw.rules.into_iter().map(|rule| {
            let keywords = rule.keywords.iter().map(|word| word.to_lowercase());
            Arc::new(RuleConfig {
                keywords: keywords.collect(),
                ..rule
            })
        });
        Ok(Self {
            prefilter: raw.prefilter,
            filter: raw.filter,
            rules: rules.collect(),
            max_decode_depth: raw.max_decode_depth.unwrap_or(DEFAULT_DECODE_DEPTH),
        })
    }

    pub fn patterns(&self) -> Result<Vec<Patterns>> {
        let ids: HashSet<&str> = self.rules.iter().map(|rule| rule.id.as_str()).collect();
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
            for component in &rule.components {
                if component.id == rule.id || !ids.contains(component.id.as_str()) {
                    bail!("{}: unknown component rule {:?}", rule.id, component.id);
                }
            }
            Ok(patterns)
        });
        checked.collect()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::Config;

    #[test]
    fn refuses_a_list_in_place_of_an_object() {
        for (config, name) in [
            (json!([]), "Raw"),
            (json!({"extend": ["base.toml"]}), "Extend"),
            (json!({"rules": [["x", "d", "re"]]}), "RuleConfig"),
            (
                json!({"rules": [{"id": "a", "regex": "a", "components": [["b"]]}]}),
                "ComponentConfig",
            ),
        ] {
            let refusal = format!("{:#}", Config::read(&config).unwrap_err());
            assert_eq!(
                refusal,
                format!("invalid h56m config: invalid type: sequence, expected struct {name}")
            );
        }
    }

    #[test]
    fn names_the_struct_when_another_type_stands_in_its_place() {
        let refusal = format!("{:#}", Config::read(&json!({"rules": ["x"]})).unwrap_err());
        assert_eq!(
            refusal,
            "invalid h56m config: invalid type: string \"x\", expected struct RuleConfig"
        );
    }
}
