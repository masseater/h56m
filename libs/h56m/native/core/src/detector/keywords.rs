use anyhow::Result;

use super::literals::Literals;

const COMMON: &[u8] = b" etaoinsrhldcumfpgwybvkxjqz0123456789_-./";
const QUAD: usize = 4;
const STEP: usize = 8;
const WINDOW: usize = STEP + 2;
const BITS: u32 = 21;
const BLOCKS: usize = 1 << (BITS - 6);
const SLOTS: usize = 1 << 16;
const FIRST_THREE: u32 = 0x9e37_7900;
const ALL_FOUR: u32 = 0x9e37_79b1;
const TOGETHER: usize = 64;

pub fn weight(byte: u8) -> u64 {
    COMMON
        .iter()
        .position(|common| *common == byte)
        .map_or(8, |index| 60 - index as u64)
}

fn quad(text: &[u8]) -> u32 {
    let short = || {
        text.iter()
            .rev()
            .fold(0, |quad, byte| quad << 8 | u32::from(*byte))
    };
    text.first_chunk()
        .map_or_else(short, |bytes| u32::from_le_bytes(*bytes))
}

const fn bit_of(quad: u32) -> usize {
    (quad.wrapping_mul(ALL_FOUR) >> (32 - BITS)) as usize
}

fn marks(bits: &[u64; BLOCKS], window: &[u8; WINDOW]) -> u64 {
    let mark = |at: usize| {
        let bit = bit_of(quad(&window[at..]));
        bits[bit / 64] >> (bit % 64) & 1
    };
    mark(0) | mark(2) << 1 | mark(4) << 2 | mark(6) << 3
}

fn rarest(word: &[u8]) -> usize {
    let cost = |at: usize| -> u64 {
        word[at..at + QUAD]
            .iter()
            .map(|byte| weight(*byte))
            .product()
    };
    (0..word.len() - QUAD)
        .min_by_key(|at| cost(*at) + cost(at + 1))
        .unwrap_or(0)
}

struct Entry {
    next: u32,
    word: u32,
    offset: u32,
}

struct Index {
    spread: u32,
    heads: Vec<u32>,
    entries: Vec<Entry>,
}

impl Index {
    fn new(spread: u32) -> Self {
        Self {
            spread,
            heads: vec![0; SLOTS],
            entries: Vec::new(),
        }
    }

    const fn slot(&self, quad: u32) -> usize {
        (quad.wrapping_mul(self.spread) >> 16) as usize
    }

    fn insert(&mut self, quad: u32, word: usize, offset: usize) {
        let slot = self.slot(quad);
        self.entries.push(Entry {
            next: self.heads[slot],
            word: word as u32,
            offset: offset as u32,
        });
        self.heads[slot] = self.entries.len() as u32;
    }

    fn entries(&self, quad: u32) -> impl Iterator<Item = (usize, usize)> {
        let mut next = self.heads[self.slot(quad)];
        std::iter::from_fn(move || {
            let entry = &self.entries[next.checked_sub(1)? as usize];
            next = entry.next;
            Some((entry.word as usize, entry.offset as usize))
        })
    }
}

pub struct Keywords {
    words: Vec<String>,
    groups: Vec<(usize, usize)>,
    tiny: Vec<Literals>,
    bits: Vec<u64>,
    short: Index,
    long: Index,
}

fn group_of(words: &[String], word: &String) -> (usize, usize) {
    if word.len() > QUAD {
        return (word.len().min(QUAD + 1), 0);
    }
    let before = words
        .iter()
        .filter(|other| other.len() == word.len() && *other < word)
        .count();
    (word.len(), before / TOGETHER)
}

fn literals_of(words: &[String], length: usize) -> Result<Literals> {
    let mut literals: Vec<(String, usize)> = words
        .iter()
        .enumerate()
        .filter(|(_, word)| word.len() == length)
        .map(|(id, word)| (word.clone(), id))
        .collect();
    literals.sort();
    Literals::new(&literals)
}

impl Keywords {
    pub fn new(words: Vec<String>) -> Result<Self> {
        let mut keywords = Self {
            groups: words.iter().map(|word| group_of(&words, word)).collect(),
            tiny: vec![literals_of(&words, 1)?, literals_of(&words, 2)?],
            bits: Vec::new(),
            short: Index::new(FIRST_THREE),
            long: Index::new(ALL_FOUR),
            words: Vec::new(),
        };
        for (id, word) in words.iter().enumerate() {
            keywords.add(id, word.as_bytes());
        }
        keywords.words = words;
        Ok(keywords)
    }

    fn mark(&mut self, quad: u32) {
        self.bits.resize(BLOCKS, 0);
        let bit = bit_of(quad);
        self.bits[bit / 64] |= 1 << (bit % 64);
    }

    fn add(&mut self, id: usize, word: &[u8]) {
        if word.len() > QUAD {
            let rarest = rarest(word);
            for offset in [rarest, rarest + 1] {
                let quad = quad(&word[offset..]);
                self.mark(quad);
                self.long.insert(quad, id, offset);
            }
        } else if word.len() > 2 {
            let quad = quad(word);
            self.short.insert(quad, id, 0);
            for any in 0..=0xff_u32 {
                self.mark(quad << 8 | any);
                self.mark(quad | any.checked_shl(8 * word.len() as u32).unwrap_or(0));
            }
        }
    }

    pub fn word(&self, id: usize) -> &str {
        &self.words[id]
    }

    fn check(&self, text: &[u8], even: usize, found: &mut impl FnMut(usize, usize)) {
        let short = [even, even + 1].into_iter().flat_map(|at| {
            let entries = self.short.entries(quad(&text[at..]));
            entries.map(move |(word, _)| (word, at))
        });
        let long = self
            .long
            .entries(quad(&text[even..]))
            .filter_map(|(word, offset)| Some((word, even.checked_sub(offset)?)));
        for (word, at) in short.chain(long) {
            if text[at..].starts_with(self.words[word].as_bytes()) {
                found(word, at);
            }
        }
    }

    fn scan(&self, text: &[u8], found: &mut impl FnMut(usize, usize)) {
        let Some(bits) = self.bits.first_chunk() else {
            return;
        };
        let mut at = 0;
        while let Some(window) = text.get(at..).and_then(<[u8]>::first_chunk) {
            let mut marks = marks(bits, window);
            while marks != 0 {
                self.check(text, at + 2 * marks.trailing_zeros() as usize, found);
                marks &= marks - 1;
            }
            at += STEP;
        }
        for even in (at..text.len()).step_by(2) {
            self.check(text, even, found);
        }
    }

    pub fn each(&self, text: &[u8], mut found: impl FnMut(usize, usize)) {
        for literals in &self.tiny {
            literals.each(text, &mut found);
        }
        let mut hits = Vec::new();
        self.scan(text, &mut |word, at| hits.push((word, at)));
        hits.sort_by_key(|(word, _)| self.groups[*word]);
        for (word, at) in hits {
            found(word, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Keywords;
    use crate::random::Pcg;

    #[test]
    fn finds_random_words_the_shorter_ones_first_and_each_from_left_to_right() {
        const LETTERS: [&str; 6] = ["a", "b", "e", "_", "9", "é"];
        let mut random = Pcg(5);
        for _ in 0..1_000 {
            let mut joined = |longest: usize| {
                (0..=random.below(longest))
                    .map(|_| random.pick(&LETTERS))
                    .collect::<String>()
            };
            let mut words = (0..12).map(|_| joined(6)).collect::<Vec<_>>();
            words.sort_unstable();
            words.dedup();
            let text = joined(80);
            let keywords = Keywords::new(words.clone()).unwrap();
            let mut found = Vec::new();
            keywords.each(text.as_bytes(), |word, at| found.push((word, at)));
            assert!(
                found.is_sorted_by_key(|(word, _)| words[*word].len().min(5)),
                "{words:?} {text}"
            );
            found.sort_by_key(|(word, _)| *word);
            let expected = words
                .iter()
                .enumerate()
                .flat_map(|(id, word)| starts(&text, word).map(move |at| (id, at)))
                .collect::<Vec<_>>();
            assert_eq!(found, expected, "{words:?} {text}");
        }
    }

    fn starts<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
        (0..text.len()).filter(move |at| text.as_bytes()[*at..].starts_with(word.as_bytes()))
    }

    #[test]
    fn finds_what_a_naive_search_finds_at_every_alignment() {
        let words = [
            "k",
            "ab",
            "key",
            "akia",
            "token",
            "secret_key",
            "ghp_",
            "glpat-",
            "tokens",
        ];
        let keywords = Keywords::new(words.map(str::to_owned).to_vec()).unwrap();
        for pad in 0..19 {
            for tail in 0..11 {
                let text = format!(
                    "{}token ab secret_keys=ghp_akia{}tokens glpat-k{}",
                    ".".repeat(pad),
                    "x".repeat(tail),
                    ".".repeat(tail)
                );
                let mut found = Vec::new();
                keywords.each(text.as_bytes(), |word, at| {
                    found.push((keywords.word(word), at));
                });
                found.sort_unstable();
                let mut expected: Vec<(&str, usize)> = words
                    .iter()
                    .flat_map(|word| text.match_indices(word).map(|(at, _)| (*word, at)))
                    .collect();
                expected.sort_unstable();
                assert_eq!(found, expected, "{text}");
            }
        }
    }
}
