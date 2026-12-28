use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use memchr::{memchr2, memrchr2};

use super::codec::Range;
use super::config::RuleConfig;
use crate::expr::{Facts, Value};
use crate::pattern::{Groups, Matcher};
use crate::text;

pub struct Found<'a> {
    pub current: &'a [u8],
    pub fragment: &'a OnceCell<Value>,
    pub config: &'a RuleConfig,
    pub matcher: &'a Matcher,
    pub groups: &'a Groups,
    pub whole: Range,
    pub full: &'a [u8],
    pub secret: &'a Arc<[u8]>,
    pub line: &'a dyn Fn() -> &'a [u8],
}

impl Facts for Found<'_> {
    fn get(&self, name: &str) -> Value {
        let Self {
            current, config, ..
        } = self;
        let Range { start, end } = self.whole;
        match name {
            "secret" => Value::Text(Arc::clone(self.secret)),
            "match" => Value::text(self.full),
            "line" => Value::text((self.line)()),
            "rule_id" => Value::text(&config.id),
            "description" => Value::text(&config.description),
            "confidence" => Value::text(&config.confidence),
            "context" => Value::text(""),
            "fragment_raw" => self.fragment.get_or_init(|| Value::text(current)).clone(),
            "match_start_idx" => Value::Int(start as i64),
            "match_end_idx" => Value::Int(end as i64),
            "captures" => {
                let found: BTreeMap<String, Arc<[u8]>> = self
                    .matcher
                    .names()
                    .enumerate()
                    .filter_map(|(i, name)| {
                        let (start, end) = self.groups.get(i).filter(|(a, b)| a < b)?;
                        Some((name?.to_owned(), Arc::from(&current[start..end])))
                    })
                    .collect();
                Value::Captures((!found.is_empty()).then(|| Arc::new(found)))
            }
            "entropy" => {
                let letters = String::from_utf8_lossy(self.secret);
                Value::text(text::decimal(text::letter_entropy(&letters)))
            }
            "match_line_start_idx" => {
                Value::Int(memrchr2(b'\r', b'\n', &current[..start]).map_or(0, |n| n as i64 + 1))
            }
            "match_line_end_idx" => Value::Int(
                memchr2(b'\r', b'\n', &current[end..]).map_or(current.len(), |n| end + n) as i64,
            ),
            _ => Value::Nil,
        }
    }
}

pub struct FoundPath<'a> {
    pub path: &'a str,
    pub config: &'a RuleConfig,
}

impl Facts for FoundPath<'_> {
    fn get(&self, name: &str) -> Value {
        let config = self.config;
        match name {
            "secret" | "line" | "fragment_raw" | "context" => Value::text(""),
            "match" => Value::text(format!("file detected: {}", self.path)),
            "rule_id" => Value::text(&config.id),
            "description" => Value::text(&config.description),
            "confidence" => Value::text(&config.confidence),
            "entropy" => Value::text("0"),
            "captures" => Value::Captures(Some(Arc::default())),
            "match_start_idx" | "match_end_idx" | "match_line_start_idx" | "match_line_end_idx" => {
                Value::Int(0)
            }
            _ => Value::Nil,
        }
    }
}

pub struct Graded<'a> {
    pub facts: &'a dyn Facts,
    pub level: Option<&'a str>,
}

impl Facts for Graded<'_> {
    fn get(&self, name: &str) -> Value {
        match (name, self.level) {
            ("confidence", Some(level)) => Value::text(level),
            _ => self.facts.get(name),
        }
    }
}

pub struct NoFacts;

impl Facts for NoFacts {
    fn get(&self, _name: &str) -> Value {
        Value::Nil
    }
}
