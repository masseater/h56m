use anyhow::Result;

use super::literals::Literals;

const COMMON: &[u8] = b" etaoinsrhldcumfpgwybvkxjqz0123456789_-./";
const QUAD: usize = 4;
const BITS: u32 = 18;
const HEADS: usize = 1 << (BITS - 6);

pub fn weight(byte: u8) -> u64 {
    COMMON
        .iter()
        .position(|common| *common == byte)
        .map_or(8, |index| 60 - index as u64)
}

struct Entry {
    quad: u32,
    next: u32,
    word: u32,
    offset: u32,
}

pub struct Keywords {
    words: Vec<String>,
    short: Vec<Literals>,
    bits: Vec<u64>,
    heads: Vec<u32>,
    entries: Vec<Entry>,
}

const fn hash(quad: u32) -> usize {
    (quad.wrapping_mul(0x9e37_79b1) >> (32 - BITS)) as usize
}

const fn quad(text: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([text[at], text[at + 1], text[at + 2], text[at + 3]])
}

impl Keywords {
    pub fn new(words: Vec<String>) -> Result<Self> {
        let mut by_length: [Vec<(String, usize)>; QUAD] = Default::default();
        let mut bits = vec![0; HEADS];
        let mut heads = vec![0; HEADS];
        let mut entries = vec![Entry {
            quad: 0,
            next: 0,
            word: 0,
            offset: 0,
        }];
        for (id, word) in words.iter().enumerate() {
            if word.len() <= QUAD {
                by_length[word.len() - 1].push((word.clone(), id));
                continue;
            }
            let bytes = word.as_bytes();
            let cost = |at: usize| -> u64 {
                bytes[at..at + QUAD]
                    .iter()
                    .map(|byte| weight(*byte))
                    .product()
            };
            let offset = (0..word.len() - QUAD)
                .min_by_key(|at| cost(*at) + cost(at + 1))
                .unwrap_or(0);
            for at in [offset, offset + 1] {
                let quad = quad(bytes, at);
                let hash = hash(quad);
                bits[hash >> 6] |= 1_u64 << (hash & 63);
                entries.push(Entry {
                    quad,
                    next: heads[hash >> 6],
                    word: id as u32,
                    offset: at as u32,
                });
                heads[hash >> 6] = entries.len() as u32 - 1;
            }
        }
        for list in &mut by_length {
            list.sort();
        }
        Ok(Self {
            short: by_length
                .iter()
                .map(|list| Literals::new(list))
                .collect::<Result<_>>()?,
            words,
            bits,
            heads,
            entries,
        })
    }

    pub fn word(&self, id: usize) -> &str {
        &self.words[id]
    }

    fn probe(&self, text: &[u8], at: usize, quad: u32, found: &mut impl FnMut(usize, usize)) {
        let mut next = self.heads[hash(quad) >> 6];
        while next != 0 {
            let entry = &self.entries[next as usize];
            next = entry.next;
            if entry.quad != quad {
                continue;
            }
            if let Some(start) = at.checked_sub(entry.offset as usize)
                && text[start..].starts_with(self.words[entry.word as usize].as_bytes())
            {
                found(entry.word as usize, start);
            }
        }
    }

    pub fn each(&self, text: &[u8], mut found: impl FnMut(usize, usize)) {
        for literals in &self.short {
            literals.each(text, &mut found);
        }
        if self.entries.len() == 1 {
            return;
        }
        let bits: &[u64; HEADS] = self
            .bits
            .first_chunk()
            .expect("the bitmap has a fixed size");
        let bit = |hash: usize| bits[(hash >> 6) & (HEADS - 1)] >> (hash & 63);
        let mut at = 0;
        while let Some(window) = text.get(at..).and_then(<[u8]>::first_chunk::<10>) {
            let word = u64::from_le_bytes(*window.first_chunk().expect("eight of ten bytes"));
            let quads = [
                word as u32,
                (word >> 16) as u32,
                (word >> 32) as u32,
                (word >> 48) as u32 | u32::from(window[8]) << 16 | u32::from(window[9]) << 24,
            ];
            let hits = quads.map(|quad| bit(hash(quad)));
            if (hits[0] | hits[1] | hits[2] | hits[3]) & 1 == 1 {
                for (i, hit) in hits.iter().enumerate() {
                    if hit & 1 == 1 {
                        self.probe(text, at + i * 2, quads[i], &mut found);
                    }
                }
            }
            at += 8;
        }
        while at + QUAD <= text.len() {
            let quad = quad(text, at);
            if bit(hash(quad)) & 1 == 1 {
                self.probe(text, at, quad, &mut found);
            }
            at += 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Keywords;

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
