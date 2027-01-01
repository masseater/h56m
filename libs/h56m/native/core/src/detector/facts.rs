use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::range::Range;
use std::sync::Arc;

use memchr::{memchr2, memrchr2};

use super::config::RuleConfig;
use h56m_filter::{Confidence, Fact, Facts, Value};
use h56m_pattern::Matcher;
use h56m_text::{decimal, letter_entropy};

fn written(confidence: Option<Confidence>) -> Value {
    Value::text(confidence.map_or("", Confidence::name))
}

pub struct Found<'a> {
    pub current: &'a [u8],
    pub fragment: &'a OnceCell<Value>,
    pub config: &'a RuleConfig,
    pub matcher: &'a Matcher,
    pub groups: &'a [Option<Range<usize>>],
    pub whole: Range<usize>,
    pub full: &'a [u8],
    pub secret: &'a Arc<[u8]>,
    pub line: &'a dyn Fn() -> &'a [u8],
}

impl Facts for Found<'_> {
    fn get(&self, fact: Fact) -> Value {
        let Self {
            current, config, ..
        } = self;
        let Range { start, end } = self.whole;
        match fact {
            Fact::Secret => Value::Text(Arc::clone(self.secret)),
            Fact::Match => Value::text(self.full),
            Fact::Line => Value::text((self.line)()),
            Fact::RuleId => Value::text(&config.id),
            Fact::Description => Value::text(&config.description),
            Fact::Confidence => written(config.confidence),
            Fact::Context => Value::text(""),
            Fact::Fragment => self.fragment.get_or_init(|| Value::text(current)).clone(),
            Fact::MatchStart => Value::Int(start as i64),
            Fact::MatchEnd => Value::Int(end as i64),
            Fact::Captures => {
                let found: BTreeMap<String, Arc<[u8]>> = self
                    .matcher
                    .names()
                    .enumerate()
                    .filter_map(|(i, name)| {
                        let found = self.groups[i].filter(|found| !found.is_empty())?;
                        Some((name?.to_owned(), Arc::from(&current[found])))
                    })
                    .collect();
                Value::Captures((!found.is_empty()).then(|| Arc::new(found)))
            }
            Fact::Entropy => {
                let letters = String::from_utf8_lossy(self.secret);
                Value::text(decimal(letter_entropy(&letters)))
            }
            Fact::MatchLineStart => {
                Value::Int(memrchr2(b'\r', b'\n', &current[..start]).map_or(0, |n| n as i64 + 1))
            }
            Fact::MatchLineEnd => Value::Int(
                memchr2(b'\r', b'\n', &current[end..]).map_or(current.len(), |n| end + n) as i64,
            ),
        }
    }
}

pub struct FoundPath<'a> {
    pub path: &'a str,
    pub config: &'a RuleConfig,
}

impl Facts for FoundPath<'_> {
    fn get(&self, fact: Fact) -> Value {
        let config = self.config;
        match fact {
            Fact::Secret | Fact::Line | Fact::Fragment | Fact::Context => Value::text(""),
            Fact::Match => Value::text(format!("file detected: {}", self.path)),
            Fact::RuleId => Value::text(&config.id),
            Fact::Description => Value::text(&config.description),
            Fact::Confidence => written(config.confidence),
            Fact::Entropy => Value::text("0"),
            Fact::Captures => Value::Captures(Some(Arc::default())),
            Fact::MatchStart | Fact::MatchEnd | Fact::MatchLineStart | Fact::MatchLineEnd => {
                Value::Int(0)
            }
        }
    }
}

pub struct Graded<'a> {
    pub facts: &'a dyn Facts,
    pub confidence: Option<Confidence>,
}

impl Facts for Graded<'_> {
    fn get(&self, fact: Fact) -> Value {
        match (fact, self.confidence) {
            (Fact::Confidence, Some(confidence)) => Value::text(confidence.name()),
            _ => self.facts.get(fact),
        }
    }
}
