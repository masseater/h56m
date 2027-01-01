#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Range {
    pub start: usize,
    pub end: usize,
}

impl Range {
    #[must_use]
    pub const fn overlaps(self, o: Self) -> bool {
        o.start <= self.end && o.end >= self.start
    }

    #[must_use]
    pub fn merge(self, o: Self) -> Self {
        Self {
            start: self.start.min(o.start),
            end: self.end.max(o.end),
        }
    }
}
