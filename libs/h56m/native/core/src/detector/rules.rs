use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use h56m_filter::{Constants, Filters, Sources};
use h56m_pattern::Matcher;
use h56m_search::{Search, Wanted};

use super::config::{Config, Patterns, RuleConfig};

#[derive(Debug, Clone, Copy)]
pub enum Window {
    Any,
    Lines(usize, usize),
    Cols(usize, usize),
}

impl Window {
    fn parse(value: &str) -> Option<Self> {
        if value.is_empty() {
            return Some(Self::Any);
        }
        let (mut lines, mut cols) = (None, (0, 0));
        for token in value.split(',') {
            let (before, after, distance) = match token.split_at_checked(1)? {
                ("-", rest) => (true, false, rest),
                ("+", rest) => (false, true, rest),
                _ => (true, true, token),
            };
            let digits = distance.trim_end_matches(['L', 'C']);
            if !digits.bytes().all(|digit| digit.is_ascii_digit()) {
                return None;
            }
            let amount: usize = digits.parse().ok()?;
            let (target, amount) = match &distance[digits.len()..] {
                "L" => (lines.get_or_insert((0, 0)), amount.saturating_sub(1)),
                "C" => (&mut cols, amount),
                _ => return None,
            };
            if before {
                target.0 = target.0.max(amount);
            }
            if after {
                target.1 = target.1.max(amount);
            }
        }
        Some(lines.map_or(Self::Cols(cols.0, cols.1), |(before, after)| {
            Self::Lines(before, after)
        }))
    }
}

pub struct Component {
    pub rule: usize,
    pub window: Window,
    pub is_optional: bool,
}

fn components_of(rule: &RuleConfig, index: &HashMap<&str, usize>) -> Result<Vec<Component>> {
    rule.components
        .iter()
        .map(|component| {
            let within = &component.within;
            let window = Window::parse(within).with_context(|| {
                format!(
                    "{}: within {within:?} is not a distance, write digits and L for lines or C \
                     for bytes such as 5L or 200C, with - first for before the match or + for \
                     after it such as -2L,+10L",
                    rule.id
                )
            })?;
            Ok(Component {
                rule: index[component.id.as_str()],
                window,
                is_optional: component.optional,
            })
        })
        .collect()
}

pub struct Rule {
    pub config: Arc<RuleConfig>,
    path: Option<Matcher>,
    pub filter: Option<usize>,
    pub prefilter: Option<usize>,
    pub components: Vec<Component>,
}

impl Rule {
    pub fn reads_text(&self) -> bool {
        !self.config.regex.is_empty()
    }

    pub fn covers_path(&self, path: &str) -> Result<bool> {
        let Some(matcher) = &self.path else {
            return Ok(true);
        };
        matcher.check().with_context(|| self.config.id.clone())?;
        Ok(matcher.is_match(path.as_bytes()))
    }
}

pub struct Rules {
    pub all: Vec<Rule>,
    pub least_specific: i64,
    pub prefilter: Option<usize>,
    pub filter: Option<usize>,
    pub prefilters: Filters,
    pub filters: Filters,
    pub search: Search,
}

impl Rules {
    pub fn new(config: &Config, patterns: Vec<Patterns>) -> Result<Self> {
        let mut read: Vec<(&Arc<RuleConfig>, Patterns)> =
            config.rules.iter().zip(patterns).collect();
        read.sort_by_key(|(rule, _)| std::cmp::Reverse(rule.specificity));
        let mut filters = Sources::filters();
        let mut prefilters = Sources::prefilters();
        let own: Vec<(Option<usize>, Option<usize>)> = read
            .iter()
            .map(|(rule, _)| {
                let filter = filters.add(&rule.filter, &format!("filter of {}", rule.id));
                let what = format!("prefilter of {}", rule.id);
                (filter, prefilters.add(&rule.prefilter, &what))
            })
            .collect();
        let prefilter = prefilters.add(&config.prefilter, "prefilter");
        let filter = filters.add(&config.filter, "global filter");
        let mut constants = Constants::default();
        let filters = filters.compiled(&mut constants)?;
        let prefilters = prefilters.compiled(&mut constants)?;
        let places = read.iter().enumerate();
        let index: HashMap<&str, usize> = places
            .map(|(place, (rule, _))| (rule.id.as_str(), place))
            .collect();
        let rules = config.rules.iter();
        let mut wanted = Vec::with_capacity(read.len());
        let all = read
            .into_iter()
            .zip(own)
            .map(|((config, patterns), (filter, prefilter))| {
                wanted.push(Wanted {
                    id: config.id.clone(),
                    keywords: config.keywords.clone(),
                    regex: patterns.regex,
                    is_reported: !config.skip_report,
                });
                Ok(Rule {
                    config: Arc::clone(config),
                    path: patterns.path.map(Matcher::of),
                    filter,
                    prefilter,
                    components: components_of(config, &index)?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            all,
            least_specific: rules.map(|rule| rule.specificity).min().unwrap_or(0),
            prefilter,
            filter,
            prefilters,
            filters,
            search: Search::new(wanted)?,
        })
    }
}
