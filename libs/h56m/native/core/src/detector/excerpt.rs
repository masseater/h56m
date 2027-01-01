use std::range::Range;
use std::sync::Arc;

use aho_corasick::{AhoCorasick, AhoCorasickKind};
use anyhow::Result;
use memchr::memmem;

use super::hits::{Hit, attached};
use h56m_text::{joined, line_end, line_start};

const MASK: &str = "*";

fn hidden_part(text: &[u8], hit: &Hit) -> Range<usize> {
    let found = if hit.encoded || hit.secret.is_empty() {
        None
    } else {
        memmem::find(&text[hit.start..hit.end], &hit.secret)
    };
    let start = hit.start + found.unwrap_or(0);
    let end = found.map_or(hit.end, |_| start + hit.secret.len());
    Range { start, end }
}

pub struct Secrets(AhoCorasick);

impl Secrets {
    pub fn of<'a>(hits: impl Iterator<Item = &'a Vec<Hit>>) -> Result<Self> {
        let all = hits.flat_map(|hits| hits.iter().chain(attached(hits)));
        let mut secrets: Vec<&[u8]> = all.map(|hit| &*hit.secret).collect();
        secrets.sort_unstable();
        secrets.dedup();
        secrets.retain(|secret| !secret.is_empty());
        let automaton = AhoCorasick::builder()
            .kind(Some(AhoCorasickKind::ContiguousNFA))
            .build(secrets)?;
        Ok(Self(automaton))
    }
}

pub struct Excerpts<'a> {
    text: &'a [u8],
    hidden: Vec<Range<usize>>,
    secrets: &'a Secrets,
    line: Range<usize>,
    shown: Option<Arc<str>>,
}

impl<'a> Excerpts<'a> {
    pub fn new(text: &'a [u8], hits: &[Hit], secrets: &'a Secrets) -> Self {
        let hidden = hits.iter().chain(attached(hits));
        Self {
            text,
            hidden: joined(hidden.map(|hit| hidden_part(text, hit))),
            secrets,
            line: Range::default(),
            shown: None,
        }
    }

    fn masked(&self) -> String {
        let Range { start, end } = self.line;
        let line = &self.text[self.line];
        let first = self.hidden.partition_point(|part| part.end <= start);
        let parts = self.hidden[first..].iter();
        let mut hidden: Vec<_> = parts
            .take_while(|part| part.start < end)
            .map(|part| Range {
                start: part.start.max(start) - start,
                end: part.end.min(end) - start,
            })
            .collect();
        hidden.extend(
            self.secrets
                .0
                .find_overlapping_iter(line)
                .map(|at| Range::from(at.range())),
        );
        let mut shown = String::new();
        let mut at = 0;
        for part in joined(hidden) {
            shown.push_str(&String::from_utf8_lossy(&line[at..part.start]));
            let units = String::from_utf8_lossy(&line[part]).encode_utf16().count();
            shown.push_str(&MASK.repeat(units));
            at = part.end;
        }
        shown.push_str(&String::from_utf8_lossy(&line[at..]));
        shown.truncate(shown.trim_end_matches('\r').len());
        shown
    }

    pub fn of(&mut self, hit: &Hit) -> Arc<str> {
        if hit.secret.is_empty() {
            return Arc::default();
        }
        if let Some(shown) = &self.shown
            && (self.line.start..=self.line.end).contains(&hit.start)
        {
            return Arc::clone(shown);
        }
        self.line = Range {
            start: line_start(self.text, hit.start),
            end: line_end(self.text, hit.start),
        };
        Arc::clone(self.shown.insert(self.masked().into()))
    }
}
