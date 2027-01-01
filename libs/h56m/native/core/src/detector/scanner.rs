use std::borrow::Cow;

use anyhow::Result;
use h56m_search::Text;

use super::codec;
use super::config::Config;
use super::hits::Hit;
use super::judge::{Judge, Target};
use super::rules::{Rule, Rules};

pub struct Scanner {
    rules: Rules,
    max_decode_depth: usize,
}

impl Scanner {
    pub fn new(config: &Config) -> Result<Self> {
        Ok(Self {
            rules: Rules::new(config)?,
            max_decode_depth: config.max_decode_depth,
        })
    }

    pub fn rule(&self, hit: &Hit) -> &Rule {
        &self.rules.all[hit.rule]
    }

    pub fn scan(&self, path: &str, raw: &[u8], is_ignored: &dyn Fn(&[u8]) -> bool) -> Vec<Hit> {
        let rules = &self.rules;
        let target = Target::new(rules, path);
        if (0..rules.all.len()).all(|rule| target.is_skipped(rule)) {
            return Vec::new();
        }
        let mut judge = Judge::new(&target, raw, is_ignored);
        let mut bytes = Cow::Borrowed(raw);
        let mut decodings = Vec::new();
        loop {
            let text = Text::new(&bytes);
            let is_last = decodings.len() == self.max_decode_depth;
            let find = || rules.search.matches(&text, |rule| target.gets(rule));
            let decode = || (!is_last).then(|| codec::decode(&bytes));
            let (matches, decoded) = if text.is_long() {
                rayon::join(find, decode)
            } else {
                (find(), decode())
            };
            judge.judge(&text, &decodings, matches);
            let Some((next, segments)) = decoded.filter(|(_, segments)| !segments.is_empty())
            else {
                return judge.reported();
            };
            decodings.push(segments);
            bytes = Cow::Owned(next);
        }
    }
}
