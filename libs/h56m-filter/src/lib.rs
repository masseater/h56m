mod check;
mod constants;
mod kind;
mod lex;
mod machine;
mod op;
mod parse;
mod shared;
mod tree;
mod value;

use std::collections::HashMap;

use anyhow::{Context, Result};
use rayon::prelude::*;

pub use constants::Constants;
pub use value::Value;

use machine::{Scope, evaluate};
use tree::Expr;

pub trait Facts {
    fn get(&self, name: &str) -> Value;
}

type Check = fn(&Expr) -> Result<()>;

pub struct Sources<'a> {
    check: Check,
    all: Vec<(&'a str, String)>,
    index: HashMap<&'a str, usize>,
}

impl<'a> Sources<'a> {
    #[must_use]
    pub fn filters() -> Self {
        Self::new(check::check_filter)
    }

    #[must_use]
    pub fn prefilters() -> Self {
        Self::new(check::check_prefilter)
    }

    fn new(check: Check) -> Self {
        Self {
            check,
            all: Vec::new(),
            index: HashMap::new(),
        }
    }

    pub fn add(&mut self, source: &'a str, name: &str) -> Option<usize> {
        if source.trim().is_empty() {
            return None;
        }
        Some(*self.index.entry(source).or_insert_with(|| {
            self.all.push((source, name.to_owned()));
            self.all.len() - 1
        }))
    }

    pub fn compiled(self, constants: &mut Constants) -> Result<Filters> {
        let parsed: Vec<Result<Expr>> = self
            .all
            .par_iter()
            .map(|(source, name)| {
                parse::parse(source)
                    .and_then(|program| (self.check)(&program).map(|()| program))
                    .with_context(|| format!("invalid {name}"))
            })
            .collect();
        let programs = parsed
            .into_iter()
            .zip(&self.all)
            .map(|(program, (_, name))| {
                let program = constants.fold(program?);
                program.with_context(|| format!("invalid {name}"))
            });
        Ok(Filters(programs.collect::<Result<_>>()?))
    }
}

pub struct Answer {
    pub skips: Result<bool>,
    pub confidence: Option<String>,
}

pub struct Filters(Vec<Expr>);

fn answered(program: &Expr, facts: &dyn Facts, path: &Value) -> Answer {
    let scope = Scope::new(facts, path);
    Answer {
        skips: evaluate(program, &scope),
        confidence: scope.confidence.take(),
    }
}

impl Filters {
    #[must_use]
    pub fn answer(&self, filter: usize, facts: &dyn Facts, path: &Value) -> Answer {
        answered(&self.0[filter], facts, path)
    }

    pub fn answers(&self, facts: &dyn Facts, path: &Value) -> impl Iterator<Item = Answer> {
        self.0
            .iter()
            .map(move |program| answered(program, facts, path))
    }
}

#[cfg(test)]
mod tests {
    use super::{Constants, Facts, Sources, Value};

    struct Secret;

    impl Facts for Secret {
        fn get(&self, name: &str) -> Value {
            match name {
                "secret" => Value::text("aB3-x"),
                _ => Value::Nil,
            }
        }
    }

    #[test]
    fn a_source_written_twice_is_one_filter_and_an_empty_one_is_none() {
        let mut sources = Sources::filters();
        let first = sources.add("len(finding.secret) == 5", "filter of a");
        assert_eq!(first, Some(0));
        assert_eq!(sources.add(" \n", "filter of b"), None);
        assert_eq!(sources.add("false", "filter of c"), Some(1));
        assert_eq!(
            sources.add("len(finding.secret) == 5", "filter of d"),
            first
        );
        let filters = sources.compiled(&mut Constants::default()).unwrap();
        let path = Value::text("a.ts");
        let skips = filters
            .answers(&Secret, &path)
            .map(|one| one.skips.unwrap());
        assert_eq!(skips.collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn an_answer_keeps_the_confidence_that_was_set_before_a_failure() {
        let mut sources = Sources::filters();
        let source = "setConfidence(\"high\") == \"high\" && int(finding.secret) > 0";
        let filter = sources.add(source, "filter").unwrap();
        let filters = sources.compiled(&mut Constants::default()).unwrap();
        let answer = filters.answer(filter, &Secret, &Value::text(""));
        assert!(answer.skips.is_err());
        assert_eq!(answer.confidence.as_deref(), Some("high"));
    }

    #[test]
    fn a_refusal_names_the_source_and_a_prefilter_reads_no_finding() {
        let refusal = |mut sources: Sources<'static>, source, name| {
            sources.add(source, name);
            let refusal = sources.compiled(&mut Constants::default()).err();
            format!("{:#}", refusal.unwrap())
        };
        let broken = refusal(Sources::filters(), "1 +", "filter of a");
        assert!(broken.starts_with("invalid filter of a: "), "{broken}");
        let late = refusal(
            Sources::prefilters(),
            "finding.secret == \"\"",
            "prefilter of a",
        );
        assert!(late.starts_with("invalid prefilter of a: "), "{late}");
    }
}
