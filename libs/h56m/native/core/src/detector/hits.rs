use std::ptr;
use std::range::Range;
use std::rc::Rc;
use std::sync::Arc;

use h56m_filter::Confidence;

#[derive(Debug)]
pub struct Near {
    pub hits: Rc<[Hit]>,
    pub range: Range<usize>,
}

#[derive(Debug)]
pub struct Hit {
    pub rule: usize,
    pub secret: Arc<[u8]>,
    pub start: usize,
    pub end: usize,
    pub start_line: usize,
    pub end_line: usize,
    pub confidence: Option<Confidence>,
    pub encoded: bool,
    pub decoded: bool,
    pub ignored: bool,
    pub components: Vec<Near>,
}

impl Hit {
    pub const fn found(rule: usize, secret: Arc<[u8]>, start: usize, end: usize) -> Self {
        Self {
            rule,
            secret,
            start,
            end,
            start_line: 1,
            end_line: 1,
            confidence: None,
            encoded: false,
            decoded: false,
            ignored: false,
            components: Vec::new(),
        }
    }
}

pub fn attached<'a>(hits: impl IntoIterator<Item = &'a Hit>) -> impl Iterator<Item = &'a Hit> {
    let hits = hits.into_iter();
    let mut near: Vec<&Near> = hits.flat_map(|hit| &hit.components).collect();
    near.sort_unstable_by_key(|near| (near.hits.as_ptr(), near.range.start));
    let mut known = (ptr::null(), 0);
    near.into_iter().flat_map(move |Near { hits, range }| {
        if known.0 != hits.as_ptr() {
            known = (hits.as_ptr(), 0);
        }
        let start = range.start.max(known.1);
        known.1 = range.end.max(start);
        &hits[start..known.1]
    })
}
