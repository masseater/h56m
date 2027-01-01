use std::iter::successors;
use std::range::Range;

use anyhow::{Result, anyhow};
use regex_automata::hybrid::LazyStateID;
use regex_automata::hybrid::dfa::{Cache, Config, DFA, OverlappingState};
use regex_automata::nfa::thompson::WhichCaptures;
use regex_automata::util::pool::Pool;
use regex_automata::{Anchored, Input, MatchKind};
use regex_syntax::hir::Hir;

use crate::compiler::{Limits, compile};

const LANES: usize = 4;
const SHORTEST_LANE: usize = 64;
const FIRST_STRIDE: usize = 16;

type Rows = [LazyStateID; LANES];
type Parts<'a> = [&'a [u8]; LANES];
type Caches = Pool<Cache, Box<dyn Fn() -> Cache + Send + Sync>>;

enum Stop {
    Found,
    Cleared,
}

struct Walk<'a> {
    dfa: &'a DFA,
    cache: &'a mut Cache,
}

fn strides(size: usize) -> impl Iterator<Item = Range<usize>> {
    successors(Some(0..FIRST_STRIDE), |part| Some(part.end..part.end * 2))
        .map(move |part| Range::from(part.start..part.end.min(size)))
        .take_while(|part| !part.is_empty())
}

impl Walk<'_> {
    fn built<E>(
        &mut self,
        build: impl FnOnce(&DFA, &mut Cache) -> Result<LazyStateID, E>,
    ) -> Result<LazyStateID, Stop> {
        let clears = self.cache.clear_count();
        match build(self.dfa, self.cache) {
            Ok(row) if self.cache.clear_count() == clears => Ok(row),
            _ => Err(Stop::Cleared),
        }
    }

    fn known(&self, row: LazyStateID, byte: u8) -> LazyStateID {
        self.dfa.next_state_untagged(self.cache, row, byte)
    }

    fn step(&mut self, row: LazyStateID, byte: u8) -> Result<LazyStateID, Stop> {
        let known = (!row.is_tagged()).then(|| self.known(row, byte));
        let next = match known {
            Some(next) if !next.is_unknown() => next,
            _ => self.built(|dfa, cache| dfa.next_state(cache, row, byte))?,
        };
        if next.is_match() {
            Err(Stop::Found)
        } else {
            Ok(next)
        }
    }

    fn follow(&mut self, row: LazyStateID, text: &[u8]) -> Result<LazyStateID, Stop> {
        text.iter().try_fold(row, |row, byte| self.step(row, *byte))
    }

    fn glide(&self, rows: &mut Rows, [a, b, c, d]: Parts<'_>) -> usize {
        if rows.iter().any(LazyStateID::is_tagged) {
            return 0;
        }
        for (at, (((a, b), c), d)) in a.iter().zip(b).zip(c).zip(d).enumerate() {
            let next = [
                self.known(rows[0], *a),
                self.known(rows[1], *b),
                self.known(rows[2], *c),
                self.known(rows[3], *d),
            ];
            if next.iter().fold(false, |any, row| any | row.is_tagged()) {
                return at;
            }
            *rows = next;
        }
        a.len()
    }

    fn abreast(&mut self, rows: &mut Rows, parts: Parts<'_>) -> Result<(), Stop> {
        let mut at = 0;
        loop {
            at += self.glide(rows, parts.map(|part| &part[at..]));
            if at == parts[0].len() {
                return Ok(());
            }
            for (row, part) in rows.iter_mut().zip(parts) {
                *row = self.step(*row, part[at])?;
            }
            at += 1;
        }
    }

    fn joined(
        &mut self,
        mut row: LazyStateID,
        text: &[u8],
        marks: impl Iterator<Item = (Range<usize>, LazyStateID)> + Clone,
    ) -> Result<LazyStateID, Stop> {
        for (part, mark) in marks.clone() {
            row = self.follow(row, &text[part])?;
            if row == mark {
                return Ok(marks.last().map_or(row, |(_, last)| last));
            }
        }
        Ok(row)
    }

    fn exists(&mut self, text: &[u8], start: usize, end: usize) -> Result<bool, Stop> {
        let size = (end - start) / LANES;
        let begins: [usize; LANES] = std::array::from_fn(|lane| start + lane * size);
        let mut rows = Rows::default();
        for (row, begin) in rows.iter_mut().zip(begins) {
            let input = Input::new(text).range(begin..);
            *row = self.built(|dfa, cache| dfa.start_state_forward(cache, &input))?;
        }
        let mut marks = Vec::new();
        for part in strides(size) {
            self.abreast(&mut rows, begins.map(|begin| &text[begin..][part]))?;
            marks.push((part, rows));
        }
        let mut row = rows[0];
        for lane in 1..LANES {
            let marks = marks.iter().map(|(part, rows)| (*part, rows[lane]));
            row = self.joined(row, &text[begins[lane]..], marks)?;
        }
        row = self.follow(row, &text[start + LANES * size..end])?;
        let last = self.built(|dfa, cache| match text.get(end) {
            Some(byte) => dfa.next_state(cache, row, *byte),
            None => dfa.next_eoi_state(cache, row),
        })?;
        Ok(last.is_match())
    }
}

pub struct Automaton {
    dfa: DFA,
    caches: Caches,
}

impl Automaton {
    pub fn new(hir: &Hir, reverse: bool, limits: Limits) -> Result<Self> {
        let nfa = compile(hir, reverse, WhichCaptures::None, limits)?;
        let kind = if reverse {
            MatchKind::All
        } else {
            MatchKind::LeftmostFirst
        };
        let config = Config::new()
            .match_kind(kind)
            .cache_capacity(limits.cache)
            .skip_cache_capacity_check(true);
        let dfa = DFA::builder()
            .configure(config)
            .build_from_nfa(nfa)
            .map_err(|error| anyhow!("{error}"))?;
        let template = dfa.clone();
        Ok(Self {
            dfa,
            caches: Pool::new(Box::new(move || template.create_cache())),
        })
    }

    pub fn exists(&self, text: &[u8], window: Range<usize>) -> bool {
        let Range { start, end } = window;
        let mut cache = self.caches.get();
        let nfa = self.dfa.get_nfa();
        let splits = !nfa.is_always_start_anchored() && !nfa.has_empty();
        if splits && end.saturating_sub(start) >= LANES * SHORTEST_LANE {
            let mut walk = Walk {
                dfa: &self.dfa,
                cache: &mut cache,
            };
            match walk.exists(text, start, end) {
                Ok(found) => return found,
                Err(Stop::Found) => return true,
                Err(Stop::Cleared) => {}
            }
        }
        let input = Input::new(text).span(start..end).earliest(!nfa.has_empty());
        self.dfa
            .try_search_fwd(&mut cache, &input)
            .is_ok_and(|found| found.is_some())
    }

    pub fn end(&self, text: &[u8], window: Range<usize>) -> Option<usize> {
        let input = Input::new(text)
            .span(window.start..window.end)
            .anchored(Anchored::Yes);
        let found = self.dfa.try_search_fwd(&mut self.caches.get(), &input);
        found.ok().flatten().map(|found| found.offset())
    }

    pub fn matches(&self, text: &[u8], starts: &[usize]) -> Vec<Range<usize>> {
        let mut cache = self.caches.get();
        let mut next = 0;
        let mut found: Vec<Range<usize>> = Vec::new();
        for start in starts {
            if *start < next {
                continue;
            }
            let input = Input::new(text).range(*start..).anchored(Anchored::Yes);
            if let Ok(Some(end)) = self.dfa.try_search_fwd(&mut cache, &input) {
                let end = end.offset();
                let is_at_the_last =
                    end == *start && found.last().is_some_and(|last| last.end == end);
                if !is_at_the_last {
                    next = end.max(start + 1);
                    found.push((*start..end).into());
                }
            }
        }
        found
    }

    pub fn starts(&self, text: &[u8], window: Range<usize>) -> Vec<usize> {
        let mut cache = self.caches.get();
        let input = Input::new(text).span(window.start..window.end);
        let mut state = OverlappingState::start();
        let found = std::iter::from_fn(|| {
            let searched = self
                .dfa
                .try_search_overlapping_rev(&mut cache, &input, &mut state);
            searched.ok().and_then(|()| state.get_match())
        });
        let mut starts: Vec<usize> = found.map(|found| found.offset()).collect();
        starts.dedup();
        starts.reverse();
        starts
    }
}
