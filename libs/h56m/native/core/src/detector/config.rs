use std::any::type_name;
use std::collections::HashSet;
use std::fmt;
use std::marker::PhantomData;

use anyhow::{Context, Result, bail};
use rayon::prelude::*;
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

#[derive(Debug, Deserialize, Clone)]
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

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct ComponentConfig {
    pub id: String,
    #[serde(default)]
    pub within: String,
    #[serde(default)]
    pub optional: bool,
}

#[derive(Debug, Default)]
pub struct Config {
    pub prefilter: String,
    pub filter: String,
    pub rules: Vec<RuleConfig>,
    pub max_decode_depth: usize,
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

fn check_patterns(rule: &RuleConfig) -> Result<()> {
    for pattern in [&rule.regex, &rule.path] {
        if !pattern.is_empty() {
            pattern::read(pattern)
                .with_context(|| format!("{}: invalid regex {pattern:?}", rule.id))?;
        }
    }
    if rule.value_group > 0 {
        let groups = pattern::read(&rule.regex)?
            .properties()
            .explicit_captures_len();
        if rule.value_group > groups {
            bail!(
                "{}: valueGroup {} is not a capture group of the regex, write a number up to \
                 {groups}",
                rule.id,
                rule.value_group
            );
        }
    }
    Ok(())
}

fn validate(config: &Config) -> Result<()> {
    let ids: HashSet<&str> = config.rules.iter().map(|rule| rule.id.as_str()).collect();
    let checked: Vec<Result<()>> = config.rules.par_iter().map(check_patterns).collect();
    for (rule, checked) in config.rules.iter().zip(checked) {
        if rule.regex.is_empty() && rule.path.is_empty() {
            bail!("{}: rule needs a regex or a path", rule.id);
        }
        if rule.regex.is_empty() && !rule.components.is_empty() {
            bail!("{}: path-only rules cannot declare components", rule.id);
        }
        checked?;
        for component in &rule.components {
            if component.id == rule.id || !ids.contains(component.id.as_str()) {
                bail!("{}: unknown component rule {:?}", rule.id, component.id);
            }
        }
    }
    Ok(())
}

pub fn load(value: &Value) -> Result<Config> {
    let raw = object(value).context("invalid h56m config")?;
    let raw = resolve(raw, 0)?;
    let mut config = Config {
        prefilter: raw.prefilter,
        filter: raw.filter,
        rules: raw.rules,
        max_decode_depth: raw.max_decode_depth.unwrap_or(DEFAULT_DECODE_DEPTH),
    };
    for rule in &mut config.rules {
        for keyword in &mut rule.keywords {
            *keyword = keyword.to_lowercase();
        }
    }
    validate(&config)?;
    Ok(config)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::load;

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
            let refusal = format!("{:#}", load(&config).unwrap_err());
            assert_eq!(
                refusal,
                format!("invalid h56m config: invalid type: sequence, expected struct {name}")
            );
        }
    }

    #[test]
    fn names_the_struct_when_another_type_stands_in_its_place() {
        let refusal = format!("{:#}", load(&json!({"rules": ["x"]})).unwrap_err());
        assert_eq!(
            refusal,
            "invalid h56m config: invalid type: string \"x\", expected struct RuleConfig"
        );
    }
}
