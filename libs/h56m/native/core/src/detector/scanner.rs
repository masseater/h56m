use std::borrow::Cow;
use std::cell::OnceCell;

use anyhow::Result;
use h56m_filter::Value;
use h56m_search::{Place as _, Text};

use super::codec;
use super::config::Config;
use super::facts::NoFacts;
use super::hits::Hit;
use super::judge::{Judge, Place};
use super::owners::Owners;
use super::rules::{Rule, Rules};

pub struct Scanner {
    rules: Rules,
    max_decode_depth: usize,
}

impl Scanner {
    pub fn new(config: &Config) -> Result<Self> {
        Ok(Self {
            rules: Rules::new(config, config.patterns()?)?,
            max_decode_depth: config.max_decode_depth,
        })
    }

    pub fn rule(&self, hit: &Hit) -> &Rule {
        &self.rules.all[hit.rule]
    }

    fn skipped(&self, path: &str, place: &Value) -> Vec<bool> {
        let answers = self.rules.prefilters.answers(&NoFacts, place);
        answers
            .map(|answer| {
                answer.skips.unwrap_or_else(|error| {
                    tracing::warn!(path, %error, "prefilter evaluation failed");
                    false
                })
            })
            .collect()
    }

    pub fn scan(&self, path: &str, raw: &[u8]) -> Result<Vec<Hit>> {
        let value = Value::text(path);
        let rules = &self.rules;
        let place = Place {
            path,
            rules: &rules.all,
            skipped: self.skipped(path, &value),
        };
        if rules.prefilter.is_some_and(|index| place.skipped[index])
            || (0..rules.all.len()).all(|rule| place.skips(rule))
        {
            return Ok(Vec::new());
        }
        let mut judge = Judge {
            rules,
            place: &place,
            path: value,
            raw,
            lines: OnceCell::new(),
            hits: Vec::new(),
            owners: Owners::default(),
        };
        let mut bytes = Cow::Borrowed(raw);
        let mut decodings = Vec::new();
        loop {
            let text = Text::new(&bytes);
            let is_last = decodings.len() == self.max_decode_depth;
            let find = || rules.search.matches(&text, &place);
            let decode = || (!is_last).then(|| codec::decode(&bytes));
            let (matches, decoded) = if text.is_long() {
                rayon::join(find, decode)
            } else {
                (find(), decode())
            };
            judge.judge(&text, &decodings, matches?)?;
            let Some((next, segments)) = decoded.filter(|(_, segments)| !segments.is_empty())
            else {
                return Ok(judge.reported());
            };
            decodings.push(segments);
            bytes = Cow::Owned(next);
        }
    }
}
