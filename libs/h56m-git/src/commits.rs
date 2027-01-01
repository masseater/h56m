use std::collections::BinaryHeap;

use anyhow::{Context, Result, bail};
use gix::ObjectId;
use gix::bstr::BString;
use gix::hashtable::{HashMap, HashSet};
use gix::objs::commit::ref_iter::Token;
use gix::objs::{CommitRefIter, Find};

const HEAD: u8 = 1;
const BASE: u8 = 2;
const SHORT: usize = 12;
const UNDECODABLE: &str = "A commit could not be decoded during traversal";

#[derive(Default)]
struct Commit {
    tree: Option<ObjectId>,
    parents: Vec<ObjectId>,
    seconds: Option<i64>,
    message: Option<BString>,
    is_cut: bool,
    reached_by: u8,
}

impl Commit {
    fn parse(mut tokens: CommitRefIter<'_>) -> Result<Self> {
        let mut commit = Self::default();
        for token in tokens.by_ref() {
            match token.context(UNDECODABLE)? {
                Token::Tree { id } => commit.tree = Some(id),
                Token::Parent { id } => commit.parents.push(id),
                _ => break,
            }
        }
        if let Some(Ok(Token::Committer { signature })) = tokens.next() {
            commit.seconds = Some(signature.seconds());
        }
        commit.message = tokens.message().ok().map(ToOwned::to_owned);
        Ok(commit)
    }

    fn known_parents(&self) -> &[ObjectId] {
        if self.is_cut { &[] } else { &self.parents }
    }
}

pub struct Step {
    pub before: Vec<ObjectId>,
    pub after: ObjectId,
}

pub type Described = (ObjectId, Option<BString>);

type Waiting = BinaryHeap<(i64, ObjectId)>;

pub struct Commits<'a, Objects> {
    objects: &'a Objects,
    cut: &'a [ObjectId],
    may_circle: bool,
    read: HashMap<ObjectId, Option<Commit>>,
    buffer: Vec<u8>,
}

impl<'a, Objects: Find> Commits<'a, Objects> {
    pub fn new(objects: &'a Objects, cut: &'a [ObjectId], may_circle: bool) -> Self {
        Self {
            objects,
            cut,
            may_circle,
            read: HashMap::default(),
            buffer: Vec::new(),
        }
    }

    fn load(&mut self, id: ObjectId) -> Result<Option<&mut Commit>> {
        if !self.read.contains_key(&id) {
            let found = self.objects.try_find(&id, &mut self.buffer)?;
            let mut commit = found
                .and_then(gix::objs::Data::try_into_commit_iter)
                .map(Commit::parse)
                .transpose()?;
            if let Some(commit) = &mut commit {
                commit.is_cut = self.cut.binary_search(&id).is_ok();
            }
            self.read.insert(id, commit);
        }
        Ok(self.read.get_mut(&id).and_then(Option::as_mut))
    }

    fn require(&mut self, id: ObjectId) -> Result<&Commit> {
        self.load(id)?
            .map(|commit| &*commit)
            .with_context(|| format!("An object with id {id} could not be found"))
    }

    fn tree_of(&mut self, id: ObjectId) -> Result<ObjectId> {
        self.require(id)?.tree.context("object parsing failed")
    }

    fn known(&self, id: ObjectId) -> Option<&Commit> {
        self.read.get(&id)?.as_ref()
    }

    fn reached_by(&self, id: ObjectId) -> u8 {
        self.known(id).map_or(0, |commit| commit.reached_by)
    }

    fn reach(&mut self, id: ObjectId, from: u8, waiting: &mut Waiting) -> Result<()> {
        let Some(commit) = self.load(id)? else {
            return Ok(());
        };
        if commit.reached_by & from != from {
            commit.reached_by |= from;
            waiting.push((commit.seconds.context(UNDECODABLE)?, id));
        }
        Ok(())
    }

    fn reaches_all(&self, start: &Commit, goals: &HashSet) -> bool {
        let mut seen = HashSet::default();
        let mut next = start.known_parents().to_vec();
        let mut left = goals.len();
        while let Some(id) = next.pop() {
            if seen.insert(id) {
                left -= usize::from(goals.contains(&id));
                next.extend(self.known(id).into_iter().flat_map(Commit::known_parents));
            }
        }
        left == 0
    }

    fn is_apart(&self, waiting: &Waiting) -> bool {
        let is_new = |id: &ObjectId| self.reached_by(*id) == HEAD;
        let goals: HashSet = waiting.iter().map(|(_, id)| *id).collect();
        !self.may_circle
            && !goals.iter().any(is_new)
            && self
                .read
                .values()
                .flatten()
                .filter(|commit| commit.reached_by == HEAD)
                .filter(|commit| !commit.known_parents().iter().any(is_new))
                .all(|oldest| self.reaches_all(oldest, &goals))
    }

    fn hide(&mut self, base: ObjectId, head: ObjectId) -> Result<()> {
        let mut waiting = Waiting::new();
        self.reach(head, HEAD, &mut waiting)?;
        self.reach(base, BASE, &mut waiting)?;
        let (mut taken, mut next_look) = (0, 1);
        while let Some((_, id)) = waiting.pop() {
            let Some(commit) = self.known(id) else {
                continue;
            };
            let from = commit.reached_by;
            for parent in commit.known_parents().to_vec() {
                self.reach(parent, from, &mut waiting)?;
            }
            taken += 1;
            if taken == next_look {
                if self.is_apart(&waiting) {
                    break;
                }
                next_look *= 2;
            }
        }
        Ok(())
    }

    pub fn range(&mut self, base: Option<ObjectId>, head: ObjectId) -> Result<Vec<ObjectId>> {
        if let Some(base) = base {
            self.hide(base, head)?;
        }
        let mut seen = HashSet::default();
        let mut range = Vec::new();
        let mut parents = vec![head];
        let mut next = 0;
        loop {
            for &id in &parents {
                if self.reached_by(id) & BASE == 0 && seen.insert(id) {
                    range.push(id);
                }
            }
            let Some(&id) = range.get(next) else {
                return Ok(range);
            };
            next += 1;
            let commit = self.require(id)?;
            if commit.is_cut && !commit.parents.is_empty() {
                bail!(
                    "this shallow clone has no history before commit {}, so the lines that the \
                     commit adds are unknown. Run git fetch --unshallow",
                    id.to_hex_with_len(SHORT)
                );
            }
            parents.clone_from(&commit.parents);
        }
    }

    pub fn oldest_first(&self, range: &[ObjectId]) -> Vec<ObjectId> {
        let parents_of = |id: ObjectId| {
            let commit = self.known(id);
            commit.map_or(&[][..], |commit| commit.parents.as_slice())
        };
        let mut children: HashMap<ObjectId, usize> = HashMap::default();
        for parent in range.iter().flat_map(|id| parents_of(*id)) {
            *children.entry(*parent).or_default() += 1;
        }
        let mut left: HashSet = range.iter().copied().collect();
        let mut order = Vec::with_capacity(range.len());
        for start in range {
            let mut next = vec![*start];
            while let Some(commit) = next.pop() {
                if !left.remove(&commit) {
                    continue;
                }
                order.push(commit);
                for parent in parents_of(commit) {
                    let waiting = children.entry(*parent).or_default();
                    *waiting = waiting.saturating_sub(1);
                    if *waiting == 0 {
                        next.push(*parent);
                    }
                }
            }
        }
        order.reverse();
        order
    }

    pub fn steps(&mut self, order: &[ObjectId]) -> Result<Vec<Step>> {
        let mut steps = Vec::with_capacity(order.len());
        for commit in order {
            let parents = self.require(*commit)?.parents.clone();
            let before = parents.into_iter().map(|parent| self.tree_of(parent));
            steps.push(Step {
                before: before.collect::<Result<_>>()?,
                after: self.tree_of(*commit)?,
            });
        }
        Ok(steps)
    }

    pub fn described(mut self, order: &[ObjectId]) -> Vec<Described> {
        let mut message = |id| self.read.get_mut(id)?.as_mut()?.message.take();
        order.iter().map(|id| (*id, message(id))).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use gix::ObjectId;

    use super::Commits;
    use crate::objects::Objects;
    use fastrand::Rng;

    fn listed(objects: &Objects, base: Option<ObjectId>, head: ObjectId) -> Vec<ObjectId> {
        let mut commits = Commits::new(objects, &[], false);
        let range = commits.range(base, head).unwrap();
        commits.oldest_first(&range)
    }

    fn line_of_commits(objects: &Objects, count: usize) -> Vec<ObjectId> {
        let mut line = vec![objects.commit(&[], 0)];
        for at in 1..count {
            line.push(objects.commit(&line[at - 1..], at));
        }
        line
    }

    struct Graph {
        objects: Objects,
        ids: Vec<ObjectId>,
        parents: Vec<Vec<usize>>,
    }

    impl Graph {
        fn random(rng: &mut Rng, are_dates_in_order: bool) -> Self {
            let objects = Objects::default();
            let (mut ids, mut parents) = (Vec::new(), Vec::new());
            for at in 0..=rng.usize(..40) {
                let near = at.min(6);
                let above: BTreeSet<usize> = (0..rng.usize(..4).min(at))
                    .map(|_| at - 1 - rng.usize(..near))
                    .collect();
                let above: Vec<usize> = above.into_iter().collect();
                let seconds = if are_dates_in_order {
                    at
                } else {
                    rng.usize(..50)
                };
                let known: Vec<ObjectId> = above.iter().map(|parent| ids[*parent]).collect();
                ids.push(objects.commit(&known, seconds));
                parents.push(above);
            }
            Self {
                objects,
                ids,
                parents,
            }
        }

        fn reached(&self, start: usize) -> BTreeSet<usize> {
            let mut seen = BTreeSet::new();
            let mut next = vec![start];
            while let Some(at) = next.pop() {
                if seen.insert(at) {
                    next.extend(&self.parents[at]);
                }
            }
            seen
        }
    }

    #[test]
    fn a_range_holds_what_the_head_reaches_and_the_base_does_not() {
        let mut rng = Rng::with_seed(0x0000_0007_0000_0029);
        for round in 0..600 {
            let graph = Graph::random(&mut rng, round % 2 == 0);
            let count = graph.ids.len();
            let (base, head) = (rng.usize(..count), rng.usize(..count));
            let hidden = graph.reached(base);
            let expected: BTreeSet<usize> =
                graph.reached(head).difference(&hidden).copied().collect();
            let order = listed(&graph.objects, Some(graph.ids[base]), graph.ids[head]);
            let places: Vec<usize> = order
                .iter()
                .map(|listed| graph.ids.iter().position(|id| id == listed).unwrap())
                .collect();
            assert_eq!(places.len(), expected.len());
            assert_eq!(places.iter().copied().collect::<BTreeSet<_>>(), expected);
            for (at, child) in places.iter().enumerate() {
                let later = &places[at..];
                let parents = &graph.parents[*child];
                assert!(!parents.iter().any(|parent| later.contains(parent)));
            }
        }
    }

    #[test]
    fn a_commit_of_the_base_stays_hidden_behind_many_older_hidden_commits() {
        let objects = Objects::default();
        let shared = objects.commit(&[], 1_000);
        let mut base = shared;
        for seconds in (10..30).rev() {
            base = objects.commit(&[base], seconds);
        }
        let head = objects.commit(&[shared], 2_000);
        assert_eq!(listed(&objects, Some(base), head), [head]);
    }

    #[test]
    fn a_history_that_a_replacement_closes_to_a_circle_lists_each_commit_once() {
        let objects = Objects::default();
        let line = line_of_commits(&objects, 4);
        objects.replace(line[0], &[line[2]]);
        let mut commits = Commits::new(&objects, &[], true);
        for (base, count) in [(None, 4), (Some(line[1]), 1)] {
            let range = commits.range(base, line[3]).unwrap();
            let order = commits.oldest_first(&range);
            assert_eq!(order.len(), count);
            assert_eq!(order.iter().collect::<BTreeSet<_>>().len(), count);
            assert_eq!(order.last(), Some(&line[3]));
        }
    }

    #[test]
    fn a_range_near_the_head_does_not_read_the_whole_history() {
        let objects = Objects::default();
        let line = line_of_commits(&objects, 500);
        objects.opened();
        assert_eq!(listed(&objects, Some(line[496]), line[499]), line[497..]);
        let opened = objects.opened().len();
        assert!(opened < 20, "{opened}");
    }

    #[test]
    fn a_commit_at_the_edge_of_a_shallow_clone_is_refused_when_its_parent_is_unknown() {
        let objects = Objects::default();
        let line = line_of_commits(&objects, 3);
        let refusal = |cut: &[ObjectId], base| {
            let mut commits = Commits::new(&objects, cut, false);
            commits
                .range(base, line[2])
                .err()
                .map(|err| err.to_string())
        };
        let hex = line[1].to_hex_with_len(12).to_string();
        let refused = refusal(&line[1..2], None).unwrap();
        assert!(refused.contains(&hex) && refused.contains("git fetch --unshallow"));
        assert_eq!(refusal(&line[1..2], Some(line[1])), None);
        assert_eq!(refusal(&line[0..1], None), None);
    }

    #[test]
    fn a_missing_commit_is_an_error_only_in_the_range() {
        let objects = Objects::default();
        let missing = ObjectId::null(gix::hash::Kind::Sha1);
        let base = objects.commit(&[missing], 1);
        let head = objects.commit(&[base], 2);
        assert_eq!(listed(&objects, Some(base), head), [head]);
        let refusal = Commits::new(&objects, &[], false).range(None, head);
        assert_eq!(
            refusal.unwrap_err().to_string(),
            format!("An object with id {missing} could not be found")
        );
    }

    #[test]
    fn a_step_compares_the_tree_of_a_commit_with_those_of_all_parents() {
        let objects = Objects::default();
        let sides = [objects.commit(&[], 1), objects.commit(&[], 2)];
        let merge = objects.commit(&sides, 3);
        let mut commits = Commits::new(&objects, &[], false);
        let steps = commits.steps(&[sides[0], merge]).unwrap();
        let counts: Vec<usize> = steps.iter().map(|step| step.before.len()).collect();
        assert_eq!(counts, [0, 2]);
        assert!(steps.iter().all(|step| step.after == steps[0].after));
    }
}
