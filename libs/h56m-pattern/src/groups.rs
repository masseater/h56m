use std::range::Range;

use regex_automata::nfa::thompson::{NFA, State};
use regex_automata::util::look::LookMatcher;
use regex_automata::util::primitives::StateID;

const NONE: usize = usize::MAX;
const FREE: u64 = 0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Groups(Vec<usize>);

impl Groups {
    #[must_use]
    pub const fn count(&self) -> usize {
        self.0.len() / 2
    }

    #[must_use]
    pub fn get(&self, group: usize) -> Option<Range<usize>> {
        let (start, end) = (*self.0.get(group * 2)?, *self.0.get(group * 2 + 1)?);
        (start != NONE && end != NONE).then_some(Range { start, end })
    }
}

#[derive(Clone, Copy)]
enum Frame {
    Visit(StateID, usize),
    Restore(usize, usize),
}

struct Visited {
    keys: Vec<u64>,
    count: usize,
}

impl Visited {
    fn sized(size: usize) -> Self {
        Self {
            keys: vec![FREE; size],
            count: 0,
        }
    }

    fn insert(&mut self, key: u64) -> bool {
        let mask = self.keys.len() - 1;
        let mut slot = (key.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 20) as usize & mask;
        while self.keys[slot] != FREE {
            if self.keys[slot] == key {
                return false;
            }
            slot = (slot + 1) & mask;
        }
        self.keys[slot] = key;
        self.count += 1;
        if self.count * 2 > self.keys.len() {
            let grown = Self::sized(self.keys.len() * 4);
            for key in std::mem::replace(self, grown).keys {
                if key != FREE {
                    self.insert(key);
                }
            }
        }
        true
    }
}

pub fn trace(nfa: Option<&NFA>, text: &[u8], whole: Range<usize>) -> Groups {
    let mut slots = vec![whole.start, whole.end];
    if let Some(nfa) = nfa.filter(|nfa| nfa.group_info().slot_len() > slots.len()) {
        slots.resize(nfa.group_info().slot_len(), NONE);
        walk(nfa, text, whole, &mut slots);
    }
    Groups(slots)
}

fn walk(nfa: &NFA, text: &[u8], whole: Range<usize>, slots: &mut [usize]) {
    let Range { start, end } = whole;
    let looks = LookMatcher::new();
    let many = nfa.states().len() as u64;
    let mut visited = Visited::sized(((end - start) * 8).next_power_of_two().clamp(256, 1 << 14));
    let mut stack = vec![Frame::Visit(nfa.start_anchored(), start)];
    while let Some(frame) = stack.pop() {
        let (mut id, mut at) = match frame {
            Frame::Restore(slot, old) => {
                slots[slot] = old;
                continue;
            }
            Frame::Visit(id, at) => (id, at),
        };
        loop {
            let taken =
                |next: &dyn Fn(u8) -> Option<StateID>| (at < end).then(|| next(text[at])).flatten();
            let state = nfa.state(id);
            let next = match state {
                State::ByteRange { trans } => {
                    taken(&|byte| trans.matches_byte(byte).then_some(trans.next))
                }
                State::Sparse(sparse) => taken(&|byte| sparse.matches_byte(byte)),
                State::Dense(dense) => taken(&|byte| dense.matches_byte(byte)),
                State::Look { look, next } => looks.matches(*look, text, at).then_some(*next),
                State::Capture { next, slot, .. } => {
                    stack.push(Frame::Restore(slot.as_usize(), slots[slot.as_usize()]));
                    slots[slot.as_usize()] = at;
                    Some(*next)
                }
                State::Union { .. } | State::BinaryUnion { .. }
                    if !visited.insert((at - start) as u64 * many + id.as_u64() + 1) =>
                {
                    None
                }
                State::Union { alternates } => {
                    let others = alternates.iter().skip(1).rev();
                    stack.extend(others.map(|other| Frame::Visit(*other, at)));
                    alternates.first().copied()
                }
                State::BinaryUnion { alt1, alt2 } => {
                    stack.push(Frame::Visit(*alt2, at));
                    Some(*alt1)
                }
                State::Match { .. } if at == end => return,
                State::Fail | State::Match { .. } => None,
            };
            let Some(next) = next else {
                break;
            };
            at += usize::from(!state.is_epsilon());
            id = next;
        }
    }
}
