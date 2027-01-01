use std::range::Range;

#[must_use]
pub fn joined(ranges: impl IntoIterator<Item = Range<usize>>) -> Vec<Range<usize>> {
    let mut ranges: Vec<_> = ranges.into_iter().collect();
    ranges.sort_unstable_by_key(|range| range.start);
    ranges.dedup_by(|next, last| {
        let touches = next.start <= last.end;
        if touches {
            last.end = last.end.max(next.end);
        }
        touches
    });
    ranges
}

#[cfg(test)]
mod tests {
    use super::joined;

    #[test]
    fn ranges_that_touch_or_overlap_become_one() {
        let ranges = [(6, 9), (0, 2), (2, 3), (7, 8), (4, 4), (12, 13), (9, 10)];
        let joined = joined(ranges.map(|(start, end)| (start..end).into()));
        let joined: Vec<_> = joined.iter().map(|part| (part.start, part.end)).collect();
        assert_eq!(joined, [(0, 3), (4, 4), (6, 10), (12, 13)]);
    }
}
