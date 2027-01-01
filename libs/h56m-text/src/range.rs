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

#[cfg(test)]
mod tests {
    use super::Range;

    #[test]
    fn ranges_that_touch_overlap() {
        let range = |start, end| Range { start, end };
        let middle = range(3, 5);
        for (other, overlaps) in [
            (range(0, 2), false),
            (range(0, 3), true),
            (range(4, 4), true),
            (range(5, 9), true),
            (range(6, 9), false),
        ] {
            assert_eq!(middle.overlaps(other), overlaps, "{other:?}");
            assert_eq!(other.overlaps(middle), overlaps, "{other:?}");
        }
    }
}
