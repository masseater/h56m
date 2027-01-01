mod check;
mod confidence;
mod constants;
mod early;
mod fact;
mod function;
mod kind;
mod lex;
mod machine;
mod op;
mod parse;
mod shared;
mod tree;
mod value;

use std::collections::HashMap;

use anyhow::{Context, Result, bail};
use rayon::prelude::*;

pub use confidence::Confidence;
pub use fact::Fact;
pub use value::Value;

use constants::Constants;
use machine::evaluate;
use tree::Expr;

pub trait Facts {
    fn get(&self, fact: Fact) -> Value;
}

struct NoFacts;

impl Facts for NoFacts {
    fn get(&self, _fact: Fact) -> Value {
        Value::Nil
    }
}

#[derive(Default)]
struct Unique<'a> {
    all: Vec<(&'a str, String)>,
    index: HashMap<&'a str, usize>,
}

impl<'a> Unique<'a> {
    fn add(&mut self, source: &'a str, name: &str) -> Option<usize> {
        if source.trim().is_empty() {
            return None;
        }
        Some(*self.index.entry(source).or_insert_with(|| {
            self.all.push((source, name.to_owned()));
            self.all.len() - 1
        }))
    }

    fn compiled(
        self,
        check: fn(&Expr) -> Result<()>,
        constants: &mut Constants,
    ) -> Result<Vec<Expr>> {
        let parsed: Vec<Result<Expr>> = self
            .all
            .par_iter()
            .map(|(source, _)| {
                let program = parse::parse(source)?;
                check(&program)?;
                Ok(program)
            })
            .collect();
        let programs = parsed.into_iter().zip(&self.all);
        programs
            .map(|(program, (_, name))| {
                let compile = |mut program| {
                    constants.fold(&mut program)?;
                    early::end(&mut program)?;
                    Ok(program)
                };
                program
                    .and_then(compile)
                    .with_context(|| format!("invalid {name}"))
            })
            .collect()
    }
}

fn refuse_value(part: &mut Expr) -> Result<()> {
    match part {
        Expr::Finding(Fact::Line | Fact::RuleId | Fact::Description | Fact::Confidence) => Ok(()),
        Expr::Finding(fact) => {
            bail!(
                "the global filter cannot read finding.{}, decide by the path, the line or the \
                 rule, and write the form of a value that is no secret in the filter of its rule",
                fact.name()
            )
        }
        _ => Ok(()),
    }
}

#[derive(Default)]
pub struct Sources<'a> {
    filters: Unique<'a>,
    prefilters: Unique<'a>,
}

impl<'a> Sources<'a> {
    pub fn add_filter(&mut self, source: &'a str, name: &str) -> Option<usize> {
        self.filters.add(source, name)
    }

    pub fn add_global_filter(&mut self, source: &'a str) -> Result<Option<usize>> {
        if let Ok(mut program) = parse::parse(source) {
            program.walk(&mut refuse_value)?;
        }
        Ok(self.add_filter(source, "global filter"))
    }

    pub fn add_prefilter(&mut self, source: &'a str, name: &str) -> Option<usize> {
        self.prefilters.add(source, name)
    }

    pub fn compiled(self) -> Result<Filters> {
        let Self {
            filters,
            prefilters,
        } = self;
        let constants = &mut Constants::default();
        Ok(Filters {
            filters: filters.compiled(check::check_filter, constants)?,
            prefilters: prefilters.compiled(check::check_prefilter, constants)?,
        })
    }
}

pub struct Answer {
    pub skips: Result<bool>,
    pub confidence: Option<Confidence>,
}

pub struct Filters {
    filters: Vec<Expr>,
    prefilters: Vec<Expr>,
}

impl Filters {
    #[must_use]
    pub fn answer(&self, filter: usize, facts: &dyn Facts, path: &Value) -> Answer {
        evaluate(&self.filters[filter], facts, path)
    }

    pub fn prefiltered(&self, path: &Value) -> impl Iterator<Item = Result<bool>> {
        self.prefilters
            .iter()
            .map(move |program| evaluate(program, &NoFacts, path).skips)
    }
}

#[cfg(test)]
mod tests {
    use super::{Confidence, Fact, Facts, Sources, Value};

    struct Secret;

    impl Facts for Secret {
        fn get(&self, fact: Fact) -> Value {
            match fact {
                Fact::Secret => Value::text("aB3-x"),
                _ => Value::Nil,
            }
        }
    }

    #[test]
    fn a_source_written_twice_is_one_filter_and_an_empty_one_is_none() {
        let mut sources = Sources::default();
        let first = sources.add_filter("len(finding.secret) == 5", "filter of a");
        assert_eq!(first, Some(0));
        assert_eq!(sources.add_filter(" \n", "filter of b"), None);
        assert_eq!(sources.add_filter("false", "filter of c"), Some(1));
        assert_eq!(
            sources.add_filter("len(finding.secret) == 5", "filter of d"),
            first
        );
        let filters = sources.compiled().unwrap();
        let path = Value::text("a.ts");
        let skips = [0, 1].map(|one| filters.answer(one, &Secret, &path).skips.unwrap());
        assert_eq!(skips, [true, false]);
    }

    #[test]
    fn prefilters_answer_from_the_path_alone_and_are_numbered_apart_from_the_filters() {
        let mut sources = Sources::default();
        sources.add_filter("true", "filter of a");
        let ends = "attributes.path endsWith \".md\"";
        assert_eq!(sources.add_prefilter(ends, "prefilter of a"), Some(0));
        let fails = "int(attributes.path) > 0";
        assert_eq!(sources.add_prefilter(fails, "prefilter of b"), Some(1));
        let filters = sources.compiled().unwrap();
        for (path, expected) in [("a.md", Some(true)), ("a.ts", Some(false))] {
            let path = Value::text(path);
            let answers: Vec<_> = filters.prefiltered(&path).map(Result::ok).collect();
            assert_eq!(answers, [expected, None]);
        }
    }

    #[test]
    fn an_answer_keeps_the_confidence_that_was_set_before_a_failure() {
        let mut sources = Sources::default();
        let source = "setConfidence(\"high\") == \"high\" && int(finding.secret) > 0";
        let filter = sources.add_filter(source, "filter").unwrap();
        let filters = sources.compiled().unwrap();
        let answer = filters.answer(filter, &Secret, &Value::text(""));
        assert!(answer.skips.is_err());
        assert_eq!(answer.confidence, Some(Confidence::High));
    }

    #[test]
    fn a_refusal_names_the_source_and_a_prefilter_reads_no_finding() {
        let refusal = |sources: Sources<'_>| format!("{:#}", sources.compiled().err().unwrap());
        let mut sources = Sources::default();
        sources.add_filter("1 +", "filter of a");
        let broken = refusal(sources);
        assert!(broken.starts_with("invalid filter of a: "), "{broken}");
        let mut sources = Sources::default();
        sources.add_prefilter("finding.secret == \"\"", "prefilter of a");
        let late = refusal(sources);
        assert!(late.starts_with("invalid prefilter of a: "), "{late}");
    }
}
