use std::cell::RefCell;

use anyhow::{Result, anyhow};
use regex_automata::meta::Regex;
use regex_automata::nfa::thompson::{Compiler, Config, NFA, WhichCaptures};
use regex_syntax::hir::Hir;

thread_local! {
    static COMPILER: RefCell<Compiler> = RefCell::new(Compiler::new());
}

#[derive(Clone, Copy)]
pub struct Limits {
    pub nfa: usize,
    pub cache: usize,
}

pub fn compile(hir: &Hir, reverse: bool, limits: Limits) -> Result<NFA> {
    let config = Config::new()
        .reverse(reverse)
        .nfa_size_limit(Some(limits.nfa))
        .which_captures(WhichCaptures::None);
    COMPILER.with_borrow_mut(|compiler| {
        compiler
            .configure(config)
            .build_from_hir(hir)
            .map_err(|error| anyhow!("{error}"))
    })
}

pub fn tracer(hir: &Hir, limits: Limits) -> Result<Regex> {
    let config = Regex::config()
        .auto_prefilter(false)
        .hybrid(false)
        .nfa_size_limit(Some(limits.nfa));
    Ok(Regex::builder().configure(config).build_from_hir(hir)?)
}
