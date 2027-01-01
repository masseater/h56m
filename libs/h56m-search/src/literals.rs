use aho_corasick::packed::{MatchKind as PackedKind, Searcher};
use aho_corasick::{AhoCorasick, Input, MatchKind};
use anyhow::Result;

const PACKED_LIMIT: usize = 64;

enum Engine {
    Packed(Searcher),
    Automaton(AhoCorasick),
}

struct Group {
    engine: Engine,
    ids: Vec<usize>,
}

pub struct Literals {
    groups: Vec<Group>,
}

impl Literals {
    pub fn new(words: &[(impl AsRef<[u8]>, usize)]) -> Result<Self> {
        let groups = words
            .chunks(PACKED_LIMIT)
            .map(|chunk| {
                let texts = chunk.iter().map(|(word, _)| word);
                let packed = aho_corasick::packed::Config::new()
                    .match_kind(PackedKind::LeftmostFirst)
                    .builder()
                    .extend(texts.clone())
                    .build();
                let engine = match packed {
                    Some(searcher) => Engine::Packed(searcher),
                    None => Engine::Automaton(
                        AhoCorasick::builder()
                            .match_kind(MatchKind::LeftmostFirst)
                            .build(texts)?,
                    ),
                };
                Ok(Group {
                    engine,
                    ids: chunk.iter().map(|(_, id)| *id).collect(),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self { groups })
    }

    pub fn each(&self, text: &[u8], mut found: impl FnMut(usize, usize)) {
        for group in &self.groups {
            let mut at = 0;
            while at < text.len() {
                let hit = match &group.engine {
                    Engine::Packed(searcher) => searcher.find_in(text, (at..text.len()).into()),
                    Engine::Automaton(automaton) => {
                        automaton.find(Input::new(text).range(at..text.len()))
                    }
                };
                let Some(hit) = hit else {
                    break;
                };
                found(group.ids[hit.pattern().as_usize()], hit.start());
                at = hit.start() + 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Literals;

    #[test]
    fn finds_every_start_across_groups_of_words() {
        let words: Vec<(String, usize)> = (0..200).map(|id| (format!("w{id:03}"), id)).collect();
        let text = (0..200)
            .rev()
            .map(|id| format!("w{id:03}{}", "-".repeat(id % 5)))
            .collect::<Vec<_>>()
            .concat();
        let literals = Literals::new(&words).unwrap();
        let mut found = Vec::new();
        literals.each(text.as_bytes(), |id, at| found.push((id, at)));
        found.sort_unstable();
        let expected: Vec<(usize, usize)> = words
            .iter()
            .map(|(word, id)| (*id, text.find(word).unwrap()))
            .collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn finds_overlapping_starts() {
        let literals = Literals::new(&[("aa".to_owned(), 7)]).unwrap();
        let mut found = Vec::new();
        literals.each(b"aaaa", |id, at| found.push((id, at)));
        assert_eq!(found, [(7, 0), (7, 1), (7, 2)]);
    }
}
