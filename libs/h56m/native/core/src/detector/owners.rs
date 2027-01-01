use std::cell::{Cell, OnceCell};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::Arc;

use memchr::memmem;

use super::hits::Hit;

const HEAD: usize = 32;
const PER_SECRET: usize = 256;
const PER_SORTED: usize = 2048;

fn holds(secret: &[u8], part: &[u8]) -> bool {
    match secret.len().cmp(&part.len()) {
        Ordering::Less => false,
        Ordering::Equal => secret == part,
        Ordering::Greater => memmem::find(secret, part).is_some(),
    }
}

struct Secrets {
    all: Vec<Arc<[u8]>>,
    bytes: usize,
    walked: Cell<usize>,
    sorted: OnceCell<Vec<(usize, usize)>>,
}

impl Secrets {
    fn new(hits: &[&Hit]) -> Self {
        let all: HashSet<_> = hits.iter().map(|hit| Arc::clone(&hit.secret)).collect();
        Self {
            bytes: all.iter().map(|secret| secret.len()).sum(),
            all: all.into_iter().collect(),
            walked: Cell::new(0),
            sorted: OnceCell::new(),
        }
    }

    fn tail(&self, (secret, at): (usize, usize)) -> &[u8] {
        &self.all[secret][at..]
    }

    fn head(&self, place: (usize, usize)) -> &[u8] {
        let tail = self.tail(place);
        &tail[..tail.len().min(HEAD)]
    }

    fn sorted(&self) -> Vec<(usize, usize)> {
        let all = self.all.iter().enumerate();
        let mut sorted: Vec<_> = all
            .flat_map(|(at, secret)| (0..=secret.len()).map(move |place| (at, place)))
            .collect();
        sorted.sort_unstable_by(|one, other| self.head(*one).cmp(self.head(*other)));
        sorted
    }

    fn contain(&self, part: &[u8]) -> bool {
        let walked = self.walked.get();
        if walked <= PER_SORTED.saturating_mul(self.bytes) {
            let walk = PER_SECRET * self.all.len() + self.bytes;
            self.walked.set(walked.saturating_add(walk));
            let mut all = self.all.iter();
            return all.any(|secret| holds(secret, part));
        }
        let sorted = self.sorted.get_or_init(|| self.sorted());
        let head = &part[..part.len().min(HEAD)];
        let first = sorted.partition_point(|place| self.head(*place) < head);
        sorted[first..]
            .iter()
            .take_while(|place| self.head(**place).starts_with(head))
            .any(|place| self.tail(*place).starts_with(part))
    }
}

struct Owner {
    start: usize,
    end: usize,
    reach: usize,
    secrets: Secrets,
}

struct Run {
    rule: usize,
    specificity: i64,
    owners: Vec<Owner>,
}

#[derive(Default)]
pub struct Owners {
    runs: Vec<Run>,
}

fn end_of(hit: &Hit) -> usize {
    hit.end.max(hit.start + 1)
}

impl Owners {
    pub fn add<'a>(
        &mut self,
        rule: usize,
        specificity: i64,
        hits: impl IntoIterator<Item = &'a Hit>,
    ) {
        let mut hits: Vec<&Hit> = hits.into_iter().collect();
        hits.sort_by_key(|hit| (hit.start, end_of(hit)));
        let mut reach = 0;
        let owners =
            hits.chunk_by(|one, other| one.start == other.start && end_of(one) == end_of(other));
        let owners = owners.map(|hits| {
            let end = end_of(hits[0]);
            reach = reach.max(end);
            Owner {
                start: hits[0].start,
                end,
                reach,
                secrets: Secrets::new(hits),
            }
        });
        let owners = owners.collect();
        self.runs.push(Run {
            rule,
            specificity,
            owners,
        });
    }

    pub fn beat(&self, specificity: i64, hit: &Hit) -> bool {
        let runs = self.runs.iter();
        let mut stronger = runs.filter(|run| run.rule != hit.rule && run.specificity > specificity);
        stronger.any(|run| {
            let before = run
                .owners
                .partition_point(|owner| owner.start < end_of(hit));
            run.owners[..before]
                .iter()
                .rev()
                .take_while(|owner| owner.reach > hit.start)
                .any(|owner| owner.end > hit.start && owner.secrets.contain(&hit.secret))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Owners, PER_SORTED, end_of};
    use crate::detector::hits::Hit;
    use fastrand::Rng;

    fn hits(random: &mut Rng, ranges: usize) -> Vec<Hit> {
        let count = random.usize(..12);
        let hits = (0..count).map(|_| {
            let start = random.usize(..ranges);
            let length = random.usize(..40);
            let secret = (0..length).map(|_| if random.usize(..4) == 0 { b'b' } else { b'a' });
            Hit::found(0, secret.collect(), start, start + random.usize(..ranges))
        });
        hits.collect()
    }

    #[test]
    fn a_hit_is_beaten_by_a_more_specific_one_around_it_that_holds_its_secret() {
        let mut random = Rng::with_seed(5);
        let mut beaten = 0;
        for round in 0..400 {
            let ranges = 1 + random.usize(..6);
            let runs: Vec<_> = (0..3)
                .map(|run| (run % 2, hits(&mut random, ranges)))
                .collect();
            let mut owners = Owners::default();
            for (rule, (specificity, hits)) in runs.iter().enumerate() {
                owners.add(rule, *specificity, hits);
            }
            if round % 2 == 0 {
                for owner in owners.runs.iter().flat_map(|run| &run.owners) {
                    let secrets = &owner.secrets;
                    secrets.walked.set(PER_SORTED * secrets.bytes + 1);
                }
            }
            for mut hit in hits(&mut random, ranges) {
                hit.secret = Arc::from(&hit.secret[..hit.secret.len() / 2]);
                hit.rule = random.usize(..4);
                for specificity in -1..2 {
                    let expected = runs.iter().enumerate().any(|(rule, (stronger, owners))| {
                        rule != hit.rule
                            && *stronger > specificity
                            && owners.iter().any(|owner| {
                                let secret = String::from_utf8_lossy(&owner.secret);
                                owner.start < end_of(&hit)
                                    && hit.start < end_of(owner)
                                    && secret.contains(&*String::from_utf8_lossy(&hit.secret))
                            })
                    });
                    assert_eq!(owners.beat(specificity, &hit), expected);
                    beaten += usize::from(expected);
                }
            }
        }
        assert!(beaten > 500, "{beaten}");
    }
}
