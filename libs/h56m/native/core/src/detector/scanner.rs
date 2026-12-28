use std::borrow::Cow;
use std::cell::OnceCell;

use anyhow::Result;

use super::codec;
use super::config::Config;
use super::facts::NoFacts;
use super::hits::Hit;
use super::judge::Judge;
use super::owners::Owners;
use super::rules::{Rule, Rules};
use super::survey::{CHUNK, Place, Survey};
use crate::expr::{self, Scope, Value};

pub struct Scanner {
    rules: Rules,
    survey: Survey,
    max_decode_depth: usize,
}

impl Scanner {
    pub fn new(config: &Config) -> Result<Self> {
        let rules = Rules::new(config, config.patterns()?)?;
        Ok(Self {
            survey: Survey::new(&rules.all)?,
            rules,
            max_decode_depth: config.max_decode_depth,
        })
    }

    pub fn rule(&self, hit: &Hit) -> &Rule {
        &self.rules.all[hit.rule]
    }

    fn skipped(&self, path: &str, place: &Value) -> Vec<bool> {
        let prefilters = self.rules.prefilters.iter();
        prefilters
            .map(|prefilter| {
                let scope = Scope::new(&NoFacts, place);
                expr::evaluate(prefilter, &scope).unwrap_or_else(|error| {
                    tracing::warn!(path, %error, "prefilter evaluation failed");
                    false
                })
            })
            .collect()
    }

    pub fn scan(&self, path: &str, raw: &[u8]) -> Result<Vec<Hit>> {
        let value = Value::text(path);
        let place = Place {
            path,
            skipped: self.skipped(path, &value),
        };
        let rules = &self.rules;
        if rules.prefilter.is_some_and(|index| place.skipped[index])
            || rules.all.iter().all(|rule| place.skips(rule))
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
        let mut text = Cow::Borrowed(raw);
        let mut decodings = Vec::new();
        loop {
            let is_last = decodings.len() == self.max_decode_depth;
            let find = || self.survey.matches(&rules.all, &place, &text);
            let decode = || (!is_last).then(|| codec::decode(&text));
            let (matches, decoded) = if text.len() > CHUNK {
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
            text = Cow::Owned(next);
        }
    }
}
