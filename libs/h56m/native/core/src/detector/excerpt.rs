use std::ops::Range;

use memchr::{memchr, memmem};

use super::scanner::line_start;
use crate::finding::Finding;

const MASK: &str = "*";
const LINE_END: u8 = b'\n';

fn hidden_part(text: &[u8], finding: &Finding) -> Range<usize> {
    let matched = finding.start_offset.min(text.len())..finding.end_offset.min(text.len());
    if finding.encoded || finding.secret.is_empty() {
        return matched;
    }
    memmem::find(&text[matched.clone()], finding.secret.as_bytes()).map_or_else(
        || matched.clone(),
        |found| {
            let start = matched.start + found;
            start..start + finding.secret.len()
        },
    )
}

fn hidden_in(line: &Range<usize>, text: &[u8], findings: &[Finding]) -> Vec<Range<usize>> {
    let written = &text[line.clone()];
    let mut hidden = Vec::new();
    for finding in findings {
        let part = hidden_part(text, finding);
        hidden.push(part.start.max(line.start)..part.end.min(line.end));
        if !finding.secret.is_empty() {
            let secret = finding.secret.as_bytes();
            hidden.extend(memmem::find_iter(written, secret).map(|found| {
                let start = line.start + found;
                start..start + secret.len()
            }));
        }
    }
    hidden.retain(|range| range.start < range.end);
    hidden.sort_by_key(|range| (range.start, range.end));
    hidden
}

fn masked(line: &Range<usize>, text: &[u8], hidden: &[Range<usize>]) -> String {
    let mut shown = String::new();
    let mut at = line.start;
    for range in hidden {
        let start = range.start.max(at);
        if start >= range.end {
            continue;
        }
        shown.push_str(&String::from_utf8_lossy(&text[at..start]));
        let units = String::from_utf8_lossy(&text[start..range.end])
            .encode_utf16()
            .count();
        shown.push_str(&MASK.repeat(units));
        at = range.end;
    }
    shown.push_str(&String::from_utf8_lossy(&text[at..line.end]));
    shown.trim_end_matches('\r').to_owned()
}

pub fn write_excerpts(text: &[u8], findings: &mut [Finding]) {
    let mut last: Option<(usize, String)> = None;
    for index in 0..findings.len() {
        let finding = &findings[index];
        if finding.secret.is_empty() {
            continue;
        }
        let start = line_start(text, finding.start_offset.min(text.len()));
        let excerpt = match last.take() {
            Some((line, excerpt)) if line == start => excerpt,
            _ => {
                let end = memchr(LINE_END, &text[start..]).map_or(text.len(), |at| start + at);
                let line = start..end;
                masked(&line, text, &hidden_in(&line, text, findings))
            }
        };
        findings[index].excerpt.clone_from(&excerpt);
        last = Some((start, excerpt));
    }
}
