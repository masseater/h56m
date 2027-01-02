use std::ops::Range;

use foldhash::{HashMap, HashMapExt};
use memchr::{memchr, memchr_iter, memrchr};

const MAX_DIFF_LINES: usize = 1_000_000;
const MAX_EDITS: usize = 4_096;
const NEIGHBORS: usize = 100;
const MAX_COMMON_LIMIT: u32 = 1_024;
const BLOCK: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Absent,
    Matched,
    Common,
}

fn common_prefix(old: &[u8], new: &[u8]) -> usize {
    let (old_blocks, _) = old.as_chunks::<BLOCK>();
    let (new_blocks, _) = new.as_chunks::<BLOCK>();
    let blocks = old_blocks.iter().zip(new_blocks);
    let same = BLOCK * blocks.take_while(|(old, new)| old == new).count();
    let rest = old[same..].iter().zip(&new[same..]);
    same + rest.take_while(|(old, new)| old == new).count()
}

fn common_suffix(old: &[u8], new: &[u8]) -> usize {
    let (_, old_blocks) = old.as_rchunks::<BLOCK>();
    let (_, new_blocks) = new.as_rchunks::<BLOCK>();
    let blocks = old_blocks.iter().rev().zip(new_blocks.iter().rev());
    let same = BLOCK * blocks.take_while(|(old, new)| old == new).count();
    let (old, new) = (&old[..old.len() - same], &new[..new.len() - same]);
    let rest = old.iter().rev().zip(new.iter().rev());
    same + rest.take_while(|(old, new)| old == new).count()
}

fn common_line_prefix(old: &[u8], new: &[u8]) -> usize {
    memrchr(b'\n', &old[..common_prefix(old, new)]).map_or(0, |index| index + 1)
}

fn common_line_suffix(old: &[u8], new: &[u8]) -> usize {
    let shared = common_suffix(old, new);
    let starts_line = |text: &[u8]| shared == text.len() || text[text.len() - 1 - shared] == b'\n';
    if starts_line(old) && starts_line(new) {
        return shared;
    }
    memchr(b'\n', &old[old.len() - shared..]).map_or(0, |index| shared - index - 1)
}

pub fn newlines(text: &[u8]) -> usize {
    memchr_iter(b'\n', text).count()
}

fn lines(text: &[u8]) -> Vec<&[u8]> {
    let mut start = 0;
    let unended = (!text.ends_with(b"\n")).then_some(text.len());
    memchr_iter(b'\n', text)
        .map(|index| index + 1)
        .chain(unended)
        .map(|end| &text[std::mem::replace(&mut start, end)..end])
        .collect()
}

fn count(ids: &[u32], distinct: usize) -> Vec<u32> {
    let mut counts = vec![0; distinct];
    for id in ids {
        counts[*id as usize] += 1;
    }
    counts
}

fn classify(lines: usize, distinct: &[&[u8]], in_other: &[u32]) -> Vec<Class> {
    let digits = lines.bit_width().div_ceil(2);
    let limit = MAX_COMMON_LIMIT.min(1 << digits);
    let class = |(line, count): (&&[u8], &u32)| match *count {
        0 => Class::Absent,
        count if count >= limit || line.trim_ascii_start().is_empty() => Class::Common,
        _ => Class::Matched,
    };
    distinct.iter().zip(in_other).map(class).collect()
}

fn is_among_common(absent_before: &[u32], run: &Range<usize>, at: usize) -> bool {
    let near = at.saturating_sub(NEIGHBORS).max(run.start)..(at + NEIGHBORS + 1).min(run.end);
    let before = (absent_before[at] - absent_before[near.start]) as usize;
    let after = (absent_before[near.end] - absent_before[at]) as usize;
    let common = near.len() + 1 - before - after;
    before == 0 || after == 0 || common * 4 >= common + before + after
}

fn searchable(ids: &[u32], classes: &[Class]) -> Vec<usize> {
    let class = |id: &u32| classes[*id as usize];
    let is_matched = |id: &u32| class(id) == Class::Matched;
    let mut absent_before = Vec::with_capacity(ids.len() + 1);
    let mut absent = 0;
    for id in ids {
        absent_before.push(absent);
        absent += u32::from(class(id) == Class::Absent);
    }
    absent_before.push(absent);
    let mut chosen = Vec::new();
    let mut end = 0;
    for run in ids.chunk_by(|left, right| is_matched(left) == is_matched(right)) {
        let run = end..end + run.len();
        end = run.end;
        chosen.extend(run.clone().filter(|&at| match class(&ids[at]) {
            Class::Absent => false,
            Class::Matched => true,
            Class::Common => is_among_common(&absent_before, &run, at),
        }));
    }
    chosen
}

fn needs_too_many_edits(old: &[u32], new: &[u32], distinct: usize) -> bool {
    let fewest = || {
        let (in_old, in_new) = (count(old, distinct), count(new, distinct));
        let differences = in_old.iter().zip(&in_new);
        let edits = differences.map(|(old, new)| old.abs_diff(*new) as usize);
        edits.sum::<usize>()
    };
    old.len() + new.len() > MAX_EDITS && fewest() > MAX_EDITS
}

#[derive(Default)]
struct Trace {
    reached: Vec<u32>,
    rounds: Vec<(usize, usize)>,
}

impl Trace {
    fn matched(&self, center: usize, (mut x, mut y): (usize, usize)) -> Vec<Range<usize>> {
        let mut matched = Vec::new();
        for &[(start, lowest), (end, _)] in self.rounds.array_windows().rev() {
            let reached = |diagonal: usize| {
                let above = diagonal.checked_sub(lowest)?;
                self.reached[start..end].get(above / 2)
            };
            let diagonal = x + center - y;
            let left = reached(diagonal - 1).map_or(0, |reached| *reached);
            let right = reached(diagonal + 1).map_or(0, |reached| *reached);
            let entered = enter(left, right);
            matched.push(entered + center - diagonal..y);
            y = entered + center - diagonal - usize::from(left < right);
            x = entered - usize::from(left >= right);
        }
        matched.push(0..y);
        matched
    }
}

fn enter(left: u32, right: u32) -> usize {
    left.max(right.saturating_sub(1)) as usize
}

fn matches(old: &[u32], new: &[u32]) -> Option<Vec<Range<usize>>> {
    let center = new.len().min(MAX_EDITS) + 1;
    let goal = (center + old.len()).checked_sub(new.len())?;
    let mut reached = vec![0; center + old.len().min(MAX_EDITS) + 2];
    reached[center + 1] = 1;
    let mut trace = Trace::default();
    let (mut lowest, mut highest) = (center, center);
    for edits_left in (0..=MAX_EDITS).rev() {
        let too_low = goal.saturating_sub(edits_left + lowest);
        let too_high = highest.saturating_sub(goal + edits_left);
        lowest += too_low.next_multiple_of(2);
        highest -= too_high.next_multiple_of(2);
        if lowest > highest {
            return None;
        }
        trace.rounds.push((trace.reached.len(), lowest));
        let live = (lowest..=highest).step_by(2);
        (lowest, highest) = (lowest - 1, highest + 1);
        for diagonal in live {
            let entered = enter(reached[diagonal - 1], reached[diagonal + 1]);
            let entered_y = entered + center - diagonal;
            let ahead = old.iter().skip(entered).zip(new.iter().skip(entered_y));
            let same = ahead.take_while(|(old, new)| old == new).count();
            let (x, y) = (entered + same, entered_y + same);
            if (x, y) == (old.len(), new.len()) {
                return Some(trace.matched(center, (x, y)));
            }
            reached[diagonal] = u32::try_from(x + 1).ok()?;
            trace.reached.push(reached[diagonal]);
            if y == new.len() {
                lowest = diagonal + 1;
            }
            if x == old.len() {
                highest = diagonal - 1;
                break;
            }
        }
    }
    None
}

struct Numbered<'a> {
    distinct: Vec<&'a [u8]>,
    old: Vec<u32>,
    new: Vec<u32>,
}

fn number<'a>(old: &[&'a [u8]], new: &[&[u8]]) -> Numbered<'a> {
    let mut distinct: Vec<&[u8]> = vec![&[]];
    let mut ids: HashMap<&[u8], u32> = HashMap::with_capacity(old.len());
    let mut latest = 0;
    let old = old.iter().map(|line| {
        *ids.entry(line).or_insert_with(|| {
            distinct.push(line);
            latest += 1;
            latest
        })
    });
    let old = old.collect();
    let new = new.iter().map(|line| ids.get(line).map_or(0, |id| *id));
    Numbered {
        new: new.collect(),
        distinct,
        old,
    }
}

fn retained(old: &[&[u8]], new: &[&[u8]]) -> Option<Vec<usize>> {
    let ids = number(old, new);
    let distinct = ids.distinct.len();
    let old_classes = classify(old.len(), &ids.distinct, &count(&ids.new, distinct));
    let new_classes = classify(new.len(), &ids.distinct, &count(&ids.old, distinct));
    let choose = |ids: &[u32], positions: &[usize]| -> Vec<u32> {
        positions.iter().map(|&position| ids[position]).collect()
    };
    let kept = choose(&ids.old, &searchable(&ids.old, &old_classes));
    let positions = searchable(&ids.new, &new_classes);
    let current = choose(&ids.new, &positions);
    if current.is_empty() || needs_too_many_edits(&kept, &current, distinct) {
        return None;
    }
    let mut retained = Vec::with_capacity(current.len());
    for range in matches(&kept, &current)? {
        retained.extend_from_slice(&positions[range]);
    }
    Some(retained)
}

fn joined(lines: &[&[u8]], is_added: &[bool], start: usize) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut offset = start;
    for (line, is_added) in lines.iter().zip(is_added) {
        let next = offset + line.len();
        if *is_added {
            match ranges.last_mut() {
                Some(last) if last.end == offset => last.end = next,
                _ => ranges.push(offset..next),
            }
        }
        offset = next;
    }
    ranges
}

pub fn additions(old: &[u8], new: &[u8]) -> Vec<Range<usize>> {
    let prefix = common_line_prefix(old, new);
    let suffix = common_line_suffix(&old[prefix..], &new[prefix..]);
    let old = &old[prefix..old.len() - suffix];
    let end = new.len() - suffix;
    let new = &new[prefix..end];
    if new.is_empty() {
        return Vec::new();
    }
    let whole = || std::iter::once(prefix..end).collect();
    if old.is_empty() || newlines(old) + newlines(new) + 2 > MAX_DIFF_LINES {
        return whole();
    }
    let new = lines(new);
    let Some(retained) = retained(&lines(old), &new) else {
        return whole();
    };
    let mut is_added = vec![true; new.len()];
    for line in retained {
        is_added[line] = false;
    }
    joined(&new, &is_added, prefix)
}

pub fn intersection(left: &[Range<usize>], right: &[Range<usize>]) -> Vec<Range<usize>> {
    let (mut at_left, mut at_right) = (0, 0);
    let mut both = Vec::new();
    while let (Some(a), Some(b)) = (left.get(at_left), right.get(at_right)) {
        let range = a.start.max(b.start)..a.end.min(b.end);
        if !range.is_empty() {
            both.push(range);
        }
        if a.end <= b.end {
            at_left += 1;
        } else {
            at_right += 1;
        }
    }
    both
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fmt::Write;

    use super::{
        Class, MAX_EDITS, NEIGHBORS, additions, intersection, matches, needs_too_many_edits,
        searchable,
    };
    use fastrand::Rng;

    fn split(text: &str) -> Vec<&str> {
        text.split_inclusive('\n').collect()
    }

    fn collected(old: &str, new: &str) -> Vec<(String, usize)> {
        additions(old.as_bytes(), new.as_bytes())
            .into_iter()
            .map(|range| {
                let line = new[..range.start].matches('\n').count() + 1;
                (new[range].to_owned(), line)
            })
            .collect()
    }

    fn check_line_additions(old: &str, new: &str) {
        let current = split(new);
        let mut added = vec![false; current.len()];
        let mut previous_end = 0;
        for (text, line) in collected(old, new) {
            let start = line - 1;
            let count = split(&text).len();
            assert!(start >= previous_end);
            assert!(start + count <= current.len());
            assert_eq!(current[start..start + count].concat(), text);
            added[start..start + count].fill(true);
            previous_end = start + count;
        }
        let parent = split(old);
        let mut at = 0;
        for (index, text) in current.iter().enumerate() {
            if added[index] {
                continue;
            }
            while at < parent.len() && parent[at] != *text {
                at += 1;
            }
            assert!(
                at < parent.len(),
                "retained line not found in ordered parent"
            );
            at += 1;
        }
    }

    fn numbered(prefix: &str, count: usize) -> String {
        (0..count).fold(String::new(), |mut text, index| {
            let _ = writeln!(text, "{prefix}-{index}");
            text
        })
    }

    #[test]
    fn line_additions() {
        let mut rng = Rng::with_seed(0x0000_000d_0000_001b);
        let words = [
            "one\n",
            "two\n",
            "two\n",
            "\n",
            "unicode-世界\n",
            "crlf\r\n",
        ];
        for _ in 0..500 {
            let mut old = String::new();
            let mut new = String::new();
            for _ in 0..rng.usize(..60) {
                old.push_str(words[rng.usize(..words.len())]);
            }
            for _ in 0..rng.usize(..60) {
                new.push_str(words[rng.usize(..words.len())]);
            }
            check_line_additions(&old, &new);
            check_line_additions(
                old.strip_suffix('\n').unwrap_or(&old),
                new.strip_suffix('\n').unwrap_or(&new),
            );
        }
        let old: String = numbered("old", 70_000);
        let new: String = numbered("new", 70_000);
        check_line_additions(&old, &new);
        assert_eq!(
            collected(&old, &format!("{old}secret\n")),
            [("secret\n".to_owned(), 70_001)]
        );
        assert_eq!(collected(&"x\n".repeat(1_000_000), ""), []);
        assert_eq!(
            collected(&"x\n".repeat(1_000_000), "y\nx\nz\n"),
            [("y\nx\nz\n".to_owned(), 1)]
        );
        let big: String = numbered("line", 1_000_000);
        let edited = big.replacen("line-500000\n", "secret\n", 1);
        assert_eq!(collected(&big, &edited), [("secret\n".to_owned(), 500_001)]);
    }

    #[test]
    fn line_additions_keep_new_blocks_whole() {
        let block = |i: usize| format!("  def test_{i}\n    check {i}\n  end\n\n");
        let key = concat!(
            "  def test_encrypted\n    pem = <<~EOF\n    -----BEGIN EC PRIV",
            "ATE KEY-----\n",
            "    Proc-Type: 4,ENCRYPTED\n    DEK-Info: AES-128-CBC,85743EB6FAC9EA76\n\n",
            "    MHcCAQEEIIq3fN0QJkVfSZpXXbpl8rUn\n    -----END EC PRIVATE KEY-----\n    EOF\n",
        );
        let mut old = String::new();
        let mut new = String::new();
        for i in 0..40 {
            old.push_str(&block(i));
            if i == 20 {
                new.push_str(key);
                new.push_str("  end\n\n");
            } else if !(20..=23).contains(&i) {
                new.push_str(&block(i));
            }
        }
        assert_eq!(collected(&old, &new), [(key.to_owned(), 81)]);
    }

    #[test]
    fn an_intersection_holds_what_every_side_holds() {
        let mut rng = Rng::with_seed(0x0000_0011_0000_0025);
        for _ in 0..2_000 {
            let mut side = || {
                let mut at = 0;
                let mut ranges = Vec::new();
                for _ in 0..rng.usize(..6) {
                    let start = at + rng.usize(..5);
                    at = start + 1 + rng.usize(..6);
                    ranges.push(start..at);
                    at += 1;
                }
                ranges
            };
            let (left, right) = (side(), side());
            let both = intersection(&left, &right);
            assert!(both.iter().all(|range| !range.is_empty()));
            assert!(both.is_sorted_by_key(|range| range.start));
            for byte in 0..80 {
                let holds = |ranges: &[std::ops::Range<usize>]| {
                    ranges.iter().filter(|range| range.contains(&byte)).count()
                };
                assert_eq!(holds(&both), holds(&left) * holds(&right));
            }
        }
    }

    fn plainly_matched(old: &[u32], new: &[u32]) -> Vec<usize> {
        let [n, m] = [old, new].map(|lines| i64::try_from(lines.len()).unwrap());
        let mut furthest: HashMap<(i64, i64), i64> = HashMap::from([((-1, 1), 0)]);
        let sides = |furthest: &HashMap<(i64, i64), i64>, edits: i64, diagonal: i64| {
            let left = furthest.get(&(edits - 1, diagonal - 1));
            let right = furthest.get(&(edits - 1, diagonal + 1));
            (left.map_or(-1, |x| x + 1), right.map_or(-1, |x| *x))
        };
        let is_same = |x: i64, y: i64| {
            let line = |lines: &[u32], at: i64| lines.get(usize::try_from(at).ok()?).copied();
            line(new, y).is_some() && line(old, x) == line(new, y)
        };
        let is_end = |x: i64, y: i64| x >= n && y >= m;
        let rounds = (0..=n + m).find(|edits| {
            (-edits..=*edits).step_by(2).any(|diagonal| {
                let (left, right) = sides(&furthest, *edits, diagonal);
                let mut x = left.max(right);
                while is_same(x, x - diagonal) {
                    x += 1;
                }
                furthest.insert((*edits, diagonal), x);
                is_end(x, x - diagonal)
            })
        });
        let (mut x, mut y) = (n, m);
        let mut matched = Vec::new();
        for edits in (0..=rounds.unwrap()).rev() {
            let diagonal = x - y;
            let (left, right) = sides(&furthest, edits, diagonal);
            let entered = left.max(right);
            matched.extend(
                (entered - diagonal..y)
                    .rev()
                    .map(|y| usize::try_from(y).unwrap()),
            );
            x = entered - i64::from(left > right);
            y = entered - diagonal - i64::from(left <= right);
        }
        matched.reverse();
        matched
    }

    #[test]
    fn following_only_live_diagonals_matches_the_lines_that_following_all_matches() {
        let mut rng = Rng::with_seed(0x0000_0005_0000_0013);
        for _ in 0..4_000 {
            let kinds = 1 + rng.u32(..6);
            let mut ids =
                || -> Vec<u32> { (0..rng.usize(..24)).map(|_| rng.u32(..kinds)).collect() };
            let (old, new) = (ids(), ids());
            let mut matched = matches(&old, &new).unwrap();
            matched.reverse();
            let matched: Vec<usize> = matched.into_iter().flatten().collect();
            assert_eq!(matched, plainly_matched(&old, &new), "{old:?} {new:?}");
        }
    }

    #[test]
    fn lines_are_matched_up_to_the_largest_number_of_edits() {
        let side = |id: u32, count: usize| vec![id; count];
        let half = MAX_EDITS / 2;
        for (old, new) in [(0, MAX_EDITS), (half, half), (MAX_EDITS - 1, 1)] {
            let matched = matches(&side(1, old), &side(2, new)).unwrap();
            assert!(matched.into_iter().flatten().next().is_none());
            assert!(matches(&side(1, old), &side(2, new + 1)).is_none());
        }
        assert!(matches(&[], &side(1, 3 * MAX_EDITS)).is_none());
        assert!(matches(&side(1, 3 * MAX_EDITS), &[1]).is_none());
        let long = side(1, 3 * MAX_EDITS);
        let edited = [side(2, 1), long.clone(), side(2, 1)].concat();
        let matched = matches(&long, &edited).unwrap();
        let lines: Vec<usize> = matched.into_iter().flatten().collect();
        assert_eq!(lines.len(), long.len());
        assert!(!lines.contains(&0) && !lines.contains(&(long.len() + 1)));
    }

    #[test]
    fn counts_of_lines_decide_only_when_they_need_too_many_edits() {
        let lines = |ones: usize, twos: usize| [vec![1; ones], vec![2; twos]].concat();
        let half = MAX_EDITS / 2;
        for (old, new, is_decided) in [
            (lines(half, 0), lines(0, half), false),
            (lines(half, 0), lines(0, half + 1), true),
            (lines(9 * half, half), lines(half, 9 * half), true),
            (lines(9 * half, half), lines(9 * half, half), false),
        ] {
            assert_eq!(needs_too_many_edits(&old, &new, 3), is_decided);
            assert!(!is_decided || matches(&old, &new).is_none());
        }
    }

    fn plainly_searchable(classes: &[Class], at: usize) -> bool {
        let near = |side: &mut dyn Iterator<Item = &Class>| {
            let side = side.take(NEIGHBORS);
            let side: Vec<_> = side.take_while(|class| **class != Class::Matched).collect();
            let absent = side.iter().filter(|class| ***class == Class::Absent);
            (absent.count(), side.len() + 1)
        };
        let (before, all_before) = near(&mut classes[..at].iter().rev());
        let (after, all_after) = near(&mut classes[at + 1..].iter());
        let all = all_before + all_after;
        match classes[at] {
            Class::Absent => false,
            Class::Matched => true,
            Class::Common => before == 0 || after == 0 || (all - before - after) * 4 >= all,
        }
    }

    #[test]
    fn a_common_line_is_compared_when_enough_lines_near_it_are_common() {
        let mut rng = Rng::with_seed(0x0000_0009_0000_0021);
        let mut counts = [0; 2];
        for _ in 0..300 {
            let (matched, common) = (rng.usize(..4), 1 + rng.usize(..40));
            let ids: Vec<u32> = (0..rng.usize(..400))
                .map(|_| match rng.usize(..100) {
                    at if at < matched => 1,
                    at if at < matched + common => 2,
                    _ => 0,
                })
                .collect();
            let classes = [Class::Absent, Class::Matched, Class::Common];
            let by_line: Vec<Class> = ids.iter().map(|id| classes[*id as usize]).collect();
            let expected: Vec<usize> = (0..ids.len())
                .filter(|at| plainly_searchable(&by_line, *at))
                .collect();
            counts[usize::from(expected.len() < ids.iter().filter(|id| **id > 0).count())] += 1;
            assert_eq!(searchable(&ids, &classes), expected);
        }
        assert!(counts.iter().all(|count| *count > 20), "{counts:?}");
    }
}
