use std::collections::VecDeque;
use std::ops::{Deref, Range};
use std::rc::Rc;

use anyhow::Result;
use gix::ObjectId;
use gix::objs::{Find, FindExt};

use crate::added::{additions, intersection, newlines};

const BYTE_ORDER_MARK: &[u8] = "\u{feff}".as_bytes();
const BINARY_PROBE: usize = 8_000;
const HELD: usize = 3;
const LARGEST_HELD: usize = 32 * 1_024 * 1_024;

pub struct Content(Vec<u8>);

impl Deref for Content {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.0.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&self.0)
    }
}

impl Content {
    fn is_binary(&self) -> bool {
        self[..self.len().min(BINARY_PROBE)].contains(&0)
    }
}

pub struct Contents<Objects> {
    objects: Objects,
    held: VecDeque<(ObjectId, Rc<Content>)>,
}

pub struct Added {
    pub text: Rc<Content>,
    pub ranges: Vec<Range<usize>>,
}

impl<Objects: Find> Contents<Objects> {
    pub const fn new(objects: Objects) -> Self {
        Self {
            objects,
            held: VecDeque::new(),
        }
    }

    fn load(&mut self, id: ObjectId) -> Result<Rc<Content>> {
        let known = self.held.iter().position(|(held, _)| *held == id);
        let content = if let Some((_, content)) = known.and_then(|at| self.held.remove(at)) {
            content
        } else {
            let mut data = Vec::new();
            self.objects.find(&id, &mut data)?;
            self.held.truncate(HELD - 1);
            Rc::new(Content(data))
        };
        if content.len() <= LARGEST_HELD {
            self.held.push_front((id, Rc::clone(&content)));
        }
        Ok(content)
    }

    pub fn added(&mut self, blob: ObjectId, parents: &[ObjectId]) -> Result<Added> {
        let text = self.load(blob)?;
        let mut ranges: Vec<Range<usize>> = std::iter::once(0..text.len()).collect();
        for parent in parents {
            let old = self.load(*parent)?;
            if !old.is_binary() {
                ranges = intersection(&ranges, &additions(&old, &text));
            }
        }
        Ok(Added { text, ranges })
    }
}

impl Added {
    pub fn below_lines(&self) -> impl Iterator<Item = (Range<usize>, usize)> {
        let (mut at, mut above) = (0, 0);
        self.ranges.iter().map(move |range| {
            above += newlines(&self.text[at..range.start]);
            at = range.start;
            (range.clone(), above)
        })
    }

    pub fn lines(&self) -> Vec<(usize, usize)> {
        self.below_lines()
            .filter(|(range, _)| !range.is_empty())
            .map(|(range, above)| {
                let text = &self.text[range];
                let text = text.strip_suffix(b"\n").unwrap_or(text);
                (above + 1, above + 1 + newlines(text))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Added, Contents};
    use crate::objects::Objects;

    fn texts(added: &Added) -> Vec<&[u8]> {
        let ranges = added.ranges.iter().cloned();
        ranges.map(|range| &added.text[range]).collect()
    }

    #[test]
    fn versions_of_a_file_read_newest_first_open_each_blob_once() {
        let objects = Objects::default();
        let versions: Vec<_> = (0..20)
            .map(|count| objects.blob("line\n".repeat(count).as_bytes()))
            .collect();
        let mut contents = Contents::new(&objects);
        for pair in versions.windows(2).rev() {
            contents.added(pair[1], &pair[..1]).unwrap();
        }
        assert_eq!(objects.opened().len(), versions.len());
    }

    #[test]
    fn a_line_is_added_when_no_parent_has_it() {
        let objects = Objects::default();
        let new = objects.blob(b"both\nleft\nright\nnone\n");
        let left = objects.blob(b"both\nleft\n");
        let right = objects.blob(b"both\nright\n");
        let mut contents = Contents::new(&objects);
        let mut added = |parents: &[_]| {
            let added = contents.added(new, parents).unwrap();
            let texts = texts(&added).concat();
            (String::from_utf8(texts).unwrap(), added.lines())
        };
        assert_eq!(added(&[left, right]), ("none\n".to_owned(), vec![(4, 4)]));
        assert_eq!(added(&[left]), ("right\nnone\n".to_owned(), vec![(3, 4)]));
        assert_eq!(added(&[]).1, [(1, 4)]);
    }

    #[test]
    fn a_binary_parent_and_a_byte_order_mark_do_not_hide_lines() {
        let objects = Objects::default();
        let marked = objects.blob("\u{feff}one\ntwo\n".as_bytes());
        let plain = objects.blob(b"one\n");
        let binary = objects.blob(b"one\n\0");
        let mut contents = Contents::new(&objects);
        let added = contents.added(marked, &[plain]).unwrap();
        assert_eq!(texts(&added), [b"two\n"]);
        let added = contents.added(plain, &[binary]).unwrap();
        assert_eq!(texts(&added), [b"one\n"]);
        assert_eq!(added.lines(), [(1, 1)]);
        let unchanged = contents.added(marked, &[marked]).unwrap();
        assert_eq!(unchanged.lines(), []);
    }
}
