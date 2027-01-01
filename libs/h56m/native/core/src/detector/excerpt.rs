use std::ops::Range;
use std::sync::Arc;

use aho_corasick::{AhoCorasick, AhoCorasickKind};
use anyhow::Result;
use memchr::memmem;

use super::hits::{Hit, attached};
use h56m_text::{line_end, line_start};

const MASK: &str = "*";

fn hidden_part(text: &[u8], hit: &Hit) -> Range<usize> {
    let found = if hit.encoded || hit.secret.is_empty() {
        None
    } else {
        memmem::find(&text[hit.start..hit.end], &hit.secret)
    };
    found.map_or(hit.start..hit.end, |at| {
        let start = hit.start + at;
        start..start + hit.secret.len()
    })
}

fn joined(mut parts: Vec<Range<usize>>) -> Vec<Range<usize>> {
    parts.sort_unstable_by_key(|part| part.start);
    parts.dedup_by(|part, before| {
        let is_joined = part.start <= before.end;
        if is_joined {
            before.end = before.end.max(part.end);
        }
        is_joined
    });
    parts
}

pub struct Excerpts<'a> {
    text: &'a [u8],
    hidden: Vec<Range<usize>>,
    secrets: AhoCorasick,
    line: Range<usize>,
    shown: Option<Arc<str>>,
}

impl<'a> Excerpts<'a> {
    pub fn new(text: &'a [u8], hits: &[Hit]) -> Result<Self> {
        let hits: Vec<&Hit> = hits.iter().chain(attached(hits)).collect();
        let mut secrets: Vec<&[u8]> = hits.iter().map(|hit| &*hit.secret).collect();
        secrets.sort_unstable();
        secrets.dedup();
        secrets.retain(|secret| !secret.is_empty());
        let secrets = AhoCorasick::builder()
            .kind(Some(AhoCorasickKind::ContiguousNFA))
            .build(secrets)?;
        Ok(Self {
            text,
            hidden: joined(hits.iter().map(|hit| hidden_part(text, hit)).collect()),
            secrets,
            line: 0..0,
            shown: None,
        })
    }

    fn masked(&self) -> String {
        let Range { start, end } = self.line;
        let line = &self.text[start..end];
        let first = self.hidden.partition_point(|part| part.end <= start);
        let parts = self.hidden[first..].iter();
        let mut hidden: Vec<_> = parts
            .take_while(|part| part.start < end)
            .map(|part| part.start.max(start) - start..part.end.min(end) - start)
            .collect();
        hidden.extend(
            self.secrets
                .find_overlapping_iter(line)
                .map(|at| at.range()),
        );
        let mut shown = String::new();
        let mut at = 0;
        for part in joined(hidden) {
            shown.push_str(&String::from_utf8_lossy(&line[at..part.start]));
            let units = String::from_utf8_lossy(&line[part.clone()])
                .encode_utf16()
                .count();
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
        self.line = line_start(self.text, hit.start)..line_end(self.text, hit.start);
        Arc::clone(self.shown.insert(self.masked().into()))
    }
}
