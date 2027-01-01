use std::range::Range;

use regex_automata::util::primitives::NonMaxUsize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Groups(Vec<Option<NonMaxUsize>>);

impl Groups {
    pub(crate) fn without_parts(whole: Range<usize>) -> Self {
        Self(vec![
            NonMaxUsize::new(whole.start),
            NonMaxUsize::new(whole.end),
        ])
    }

    pub(crate) const fn of(slots: Vec<Option<NonMaxUsize>>) -> Self {
        Self(slots)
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
