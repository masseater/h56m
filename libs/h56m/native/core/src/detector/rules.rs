use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use anyhow::{Context as _, Result, anyhow};
use rayon::prelude::*;

use super::config::{Config, Patterns, RuleConfig};
use super::plan::Plan;
use crate::expr::{self, Constants, Expr};
use crate::pattern::Matcher;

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

pub struct Regex {
    matcher: Matcher,
    plan: OnceLock<Result<Plan, String>>,
}

impl Regex {
    pub fn matcher(&self) -> Result<&Matcher> {
        self.matcher.check()?;
        Ok(&self.matcher)
    }
}

pub struct Rule {
    pub config: Arc<RuleConfig>,
    pub regex: Option<Regex>,
    path: Option<Matcher>,
    pub filter: Option<usize>,
    pub prefilter: Option<usize>,
    pub components: Vec<Component>,
}

impl Rule {
    pub fn plan<'a>(&self, regex: &'a Regex) -> Result<&'a Plan> {
        let build = || {
            Plan::new(regex.matcher.hir(), &self.config.keywords)
                .map_err(|error| format!("{}: {error:#}", self.config.id))
        };
        let plan = regex.plan.get_or_init(build);
        plan.as_ref().map_err(|error| anyhow!("{error}"))
    }

    pub fn covers_path(&self, path: &str) -> Result<bool> {
        let Some(matcher) = &self.path else {
            return Ok(true);
        };
        matcher.check().with_context(|| self.config.id.clone())?;
        Ok(matcher.is_match(path.as_bytes()))
    }
}

struct Programs<'a> {
    check: fn(&Expr) -> Result<()>,
    sources: Vec<(&'a str, String)>,
    index: HashMap<&'a str, usize>,
}

impl<'a> Programs<'a> {
    fn new(check: fn(&Expr) -> Result<()>) -> Self {
        Self {
            check,
            sources: Vec::new(),
            index: HashMap::new(),
        }
    }

    fn add(&mut self, source: &'a str, what: &str) -> Option<usize> {
        if source.trim().is_empty() {
            return None;
        }
        Some(*self.index.entry(source).or_insert_with(|| {
            self.sources.push((source, what.to_owned()));
            self.sources.len() - 1
        }))
    }

    fn compiled(self, constants: &mut Constants) -> Result<Vec<Expr>> {
        let parsed: Vec<Result<Expr>> = self
            .sources
            .par_iter()
            .map(|(source, what)| {
                let program = expr::parse(source);
                program
                    .and_then(|program| (self.check)(&program).map(|()| program))
                    .with_context(|| format!("invalid {what}"))
            })
            .collect();
        parsed
            .into_iter()
            .zip(&self.sources)
            .map(|(program, (_, what))| {
                let program = constants.fold(program?);
                program.with_context(|| format!("invalid {what}"))
            })
            .collect()
    }
}

pub struct Rules {
    pub all: Vec<Rule>,
    pub least_specific: i64,
    pub prefilter: Option<usize>,
    pub filter: Option<usize>,
    pub prefilters: Vec<Expr>,
    pub filters: Vec<Expr>,
}

impl Rules {
    pub fn new(config: &Config, patterns: Vec<Patterns>) -> Result<Self> {
        let mut read: Vec<(&Arc<RuleConfig>, Patterns)> =
            config.rules.iter().zip(patterns).collect();
        read.sort_by_key(|(rule, _)| std::cmp::Reverse(rule.specificity));
        let mut filters = Programs::new(expr::check_filter);
        let mut prefilters = Programs::new(expr::check_prefilter);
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
        let all = read
            .into_iter()
            .zip(own)
            .map(|((config, patterns), (filter, prefilter))| {
                Ok(Rule {
                    config: Arc::clone(config),
                    regex: patterns.regex.map(|hir| Regex {
                        matcher: Matcher::of(hir),
                        plan: OnceLock::new(),
                    }),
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
        })
    }
}
