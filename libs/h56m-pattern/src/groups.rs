use std::range::Range;

use regex_automata::nfa::thompson::NFA;
use regex_automata::nfa::thompson::backtrack::{self, BoundedBacktracker};
use regex_automata::nfa::thompson::pikevm::{self, PikeVM};
use regex_automata::util::pool::Pool;
use regex_automata::util::primitives::NonMaxUsize;
use regex_automata::{Anchored, Input};

use anyhow::Result;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Groups(Vec<Option<NonMaxUsize>>);

impl Groups {
    pub(crate) fn without_parts(whole: Range<usize>) -> Self {
        Self(vec![
            NonMaxUsize::new(whole.start),
            NonMaxUsize::new(whole.end),
        ])
    }

    #[must_use]
    pub const fn count(&self) -> usize {
        self.0.len() / 2
    }

    #[must_use]
    pub fn get(&self, group: usize) -> Option<Range<usize>> {
        let at = |slot: usize| self.0.get(slot).copied().flatten().map(NonMaxUsize::get);
        let (start, end) = (at(group * 2)?, at(group * 2 + 1)?);
        Some(Range { start, end })
    }
}

#[derive(Default)]
struct Caches {
    short: Option<backtrack::Cache>,
    long: Option<pikevm::Cache>,
}

pub struct Tracer {
    short: BoundedBacktracker,
    long: PikeVM,
    caches: Pool<Caches, fn() -> Caches>,
}

impl Tracer {
    pub fn new(nfa: NFA) -> Result<Self> {
        Ok(Self {
            short: BoundedBacktracker::new_from_nfa(nfa.clone())?,
            long: PikeVM::new_from_nfa(nfa)?,
            caches: Pool::new(Caches::default),
        })
    }

    pub fn nfa(&self) -> &NFA {
        self.long.get_nfa()
    }

    pub fn trace(&self, text: &[u8], whole: Range<usize>) -> Groups {
        let input = Input::new(text)
            .range(whole.start..whole.end)
            .anchored(Anchored::Yes);
        let mut slots = vec![None; self.nfa().group_info().slot_len()];
        let caches = &mut *self.caches.get();
        let short = caches
            .short
            .get_or_insert_with(|| self.short.create_cache());
        let is_short = self
            .short
            .try_search_slots(short, &input, &mut slots)
            .is_ok();
        if !is_short {
            let long = caches.long.get_or_insert_with(|| self.long.create_cache());
            self.long.search_slots(long, &input, &mut slots);
        }
        Groups(slots)
    }
}
