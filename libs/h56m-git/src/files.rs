use std::iter::Peekable;

use anyhow::Result;
use gix::ObjectId;
use gix::bstr::{BStr, ByteSlice};
use gix::objs::tree::{EntryRef, name_order};
use gix::objs::{Find, FindExt, TreeRefIter};

use crate::commits::Step;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Version {
    pub path: String,
    pub blob: ObjectId,
    pub parents: Vec<ObjectId>,
}

type Entries<'a> = Peekable<TreeRefIter<'a>>;

fn open<'a>(
    objects: &impl Find,
    trees: &[ObjectId],
    buffers: &'a mut Vec<Vec<u8>>,
) -> Result<Vec<Entries<'a>>> {
    buffers.resize_with(trees.len(), Vec::new);
    trees
        .iter()
        .zip(buffers)
        .map(|(id, buffer)| Ok(objects.find_tree_iter(id, buffer)?.peekable()))
        .collect()
}

fn seek<'a>(tree: &mut Entries<'a>, name: &[u8], is_tree: bool) -> Result<Option<EntryRef<'a>>> {
    while let Some(entry) = tree.next_if(|entry| {
        entry.as_ref().map_or(true, |entry| {
            name_order(entry.filename, entry.mode.is_tree(), name, is_tree).is_le()
        })
    }) {
        let entry = entry?;
        if entry.filename == name && entry.mode.is_tree() == is_tree {
            return Ok(Some(entry));
        }
    }
    Ok(None)
}

fn before(
    trees: &mut [Entries<'_>],
    name: &[u8],
    is_tree: bool,
    ids: &mut Vec<ObjectId>,
) -> Result<()> {
    ids.clear();
    for tree in trees {
        if let Some(entry) = seek(tree, name, is_tree)?
            && (is_tree || entry.mode.is_blob())
        {
            ids.push(entry.oid.to_owned());
        }
    }
    Ok(())
}

fn compare(
    objects: &impl Find,
    step: &Step,
    path: &mut Vec<u8>,
    out: &mut Vec<Version>,
) -> Result<()> {
    if step.before.contains(&step.after) {
        return Ok(());
    }
    let mut buffers = Vec::new();
    let mut trees = open(objects, &step.before, &mut buffers)?;
    let mut buffer = Vec::new();
    let mut parents = Vec::new();
    let folder = path.len();
    for entry in objects.find_tree_iter(&step.after, &mut buffer)? {
        let entry = entry?;
        let is_tree = entry.mode.is_tree();
        if !is_tree && !entry.mode.is_blob() {
            continue;
        }
        before(&mut trees, entry.filename, is_tree, &mut parents)?;
        if parents.iter().any(|parent| *parent == entry.oid) {
            continue;
        }
        let parents = std::mem::take(&mut parents);
        path.extend_from_slice(entry.filename);
        if is_tree {
            path.push(b'/');
            let inner = Step {
                before: parents,
                after: entry.oid.to_owned(),
            };
            compare(objects, &inner, path, out)?;
        } else {
            out.push(Version {
                path: path.to_str_lossy().into_owned(),
                blob: entry.oid.to_owned(),
                parents,
            });
        }
        path.truncate(folder);
    }
    Ok(())
}

pub fn changed(objects: &impl Find, step: &Step) -> Result<Vec<Version>> {
    let mut out = Vec::new();
    compare(objects, step, &mut Vec::new(), &mut out)?;
    Ok(out)
}

fn compare_index<'a>(
    objects: &impl Find,
    trees: &[ObjectId],
    folder: &BStr,
    index: &mut Peekable<impl Iterator<Item = (&'a BStr, ObjectId)>>,
    out: &mut Vec<Version>,
) -> Result<()> {
    let mut buffers = Vec::new();
    let mut trees = open(objects, trees, &mut buffers)?;
    let mut parents = Vec::new();
    while let Some(&(path, id)) = index.peek() {
        let Some(name) = path.strip_prefix(folder.as_bytes()) else {
            break;
        };
        if let Some(slash) = name.find_byte(b'/') {
            before(&mut trees, &name[..slash], true, &mut parents)?;
            let inner = path[..=folder.len() + slash].as_bstr();
            if inner == path {
                index.next();
                let step = Step {
                    before: std::mem::take(&mut parents),
                    after: id,
                };
                compare(objects, &step, &mut path.to_vec(), out)?;
            } else {
                compare_index(objects, &parents, inner, index, out)?;
            }
            continue;
        }
        index.next();
        before(&mut trees, name, false, &mut parents)?;
        if !parents.contains(&id) {
            out.push(Version {
                path: path.to_str_lossy().into_owned(),
                blob: id,
                parents: std::mem::take(&mut parents),
            });
        }
    }
    Ok(())
}

pub fn staged<'a>(
    objects: &impl Find,
    trees: &[ObjectId],
    index: impl Iterator<Item = (&'a BStr, ObjectId)>,
) -> Result<Vec<Version>> {
    let mut out = Vec::new();
    compare_index(
        objects,
        trees,
        b"".as_bstr(),
        &mut index.peekable(),
        &mut out,
    )?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use gix::ObjectId;
    use gix::bstr::ByteSlice;

    use super::{Version, changed, staged};
    use crate::commits::Step;
    use crate::objects::{FILE, Files, LINK, Objects};
    use fastrand::Rng;

    const NAMES: [&str; 6] = ["a", "a-b", "a.ts", "b", "ab", "a0"];

    fn random_path(rng: &mut Rng) -> String {
        let depth = 1 + rng.usize(..3);
        let parts: Vec<&str> = (0..depth).map(|_| rng.choice(NAMES).unwrap()).collect();
        parts.join("/")
    }

    fn random_change(rng: &mut Rng, objects: &Objects, files: &mut Files) {
        for _ in 0..rng.usize(..8) {
            let path = random_path(rng);
            let is_taken = |other: &String| {
                other.starts_with(&format!("{path}/")) || path.starts_with(&format!("{other}/"))
            };
            files.retain(|other, _| !is_taken(other));
            if rng.usize(..3) == 0 {
                files.remove(&path);
            } else {
                let mode = if rng.usize(..5) == 0 { LINK } else { FILE };
                let text = [b'0' + rng.usize(..4) as u8];
                files.insert(path, (mode, objects.blob(&text)));
            }
        }
    }

    fn compared(parents: &[Files], files: &Files) -> Vec<Version> {
        let is_file = |(mode, id): &(&str, ObjectId)| (*mode == FILE).then_some(*id);
        let versions = files.iter().filter_map(|(path, file)| {
            let parents = parents.iter().filter_map(|parent| parent.get(path));
            Some(Version {
                path: path.clone(),
                blob: is_file(file)?,
                parents: parents.filter_map(is_file).collect(),
            })
        });
        versions
            .filter(|version| !version.parents.contains(&version.blob))
            .collect()
    }

    type Index = BTreeMap<String, ObjectId>;

    fn index_of(files: &Files) -> Index {
        let files = files.iter().filter(|(_, (mode, _))| *mode == FILE);
        files.map(|(path, (_, id))| (path.clone(), *id)).collect()
    }

    fn sparse_index_of(rng: &mut Rng, objects: &Objects, files: &Files) -> Index {
        let mut index = index_of(files);
        for path in files.keys() {
            if !index.contains_key(path) {
                continue;
            }
            let slashes: Vec<(usize, &str)> = path.match_indices('/').collect();
            let Some((slash, _)) = rng.choice(slashes).filter(|_| rng.usize(..3) == 0) else {
                continue;
            };
            let folder = &path[..=slash];
            let inner = files.iter().filter_map(|(path, file)| {
                let path = path.strip_prefix(folder)?;
                Some((path.to_owned(), *file))
            });
            let tree = objects.tree(&inner.collect());
            index.retain(|path, _| !path.starts_with(folder));
            index.insert(folder.to_owned(), tree);
        }
        index
    }

    fn compared_to_index(objects: &Objects, trees: &[ObjectId], index: &Index) -> Vec<Version> {
        let entries = index
            .iter()
            .map(|(path, id)| (path.as_bytes().as_bstr(), *id));
        staged(objects, trees, entries).unwrap()
    }

    #[test]
    fn walking_trees_side_by_side_finds_what_comparing_all_paths_finds() {
        let mut rng = Rng::with_seed(0x0000_0003_0000_0017);
        for _ in 0..1_500 {
            let objects = Objects::default();
            let mut start = Files::new();
            random_change(&mut rng, &objects, &mut start);
            random_change(&mut rng, &objects, &mut start);
            let mut near = || {
                let mut files = start.clone();
                random_change(&mut rng, &objects, &mut files);
                files
            };
            let (after, mut parents) = (near(), vec![near(), near(), near()]);
            parents.truncate(rng.usize(..4));
            let before: Vec<ObjectId> = parents.iter().map(|files| objects.tree(files)).collect();
            let expected = compared(&parents, &after);
            let from_index = compared_to_index(&objects, &before, &index_of(&after));
            assert_eq!(from_index, expected);
            let sparse = sparse_index_of(&mut rng, &objects, &after);
            let mut from_sparse = compared_to_index(&objects, &before, &sparse);
            from_sparse.sort_by(|left, right| left.path.cmp(&right.path));
            assert_eq!(from_sparse, expected);
            let after = objects.tree(&after);
            let mut found = changed(&objects, &Step { before, after }).unwrap();
            found.sort_by(|left, right| left.path.cmp(&right.path));
            assert_eq!(found, expected);
        }
    }

    #[test]
    fn a_folder_that_did_not_change_is_not_opened() {
        let objects = Objects::default();
        let files = |target: &[u8]| -> Files {
            [
                ("a/b/c/target.ts", target),
                ("untouched/deep/nested/other.ts", b"other"),
            ]
            .map(|(path, text)| (path.to_owned(), (FILE, objects.blob(text))))
            .into()
        };
        let (old, new) = (files(b"old"), files(b"new"));
        let (before, after) = (vec![objects.tree(&old)], objects.tree(&new));
        objects.opened();
        let found = changed(&objects, &Step { before, after }).unwrap();
        assert_eq!(found, compared(std::slice::from_ref(&old), &new));
        assert_eq!(objects.opened().len(), 2 * 4);
    }

    #[test]
    fn staged_opens_only_the_folders_of_paths_in_the_index() {
        let objects = Objects::default();
        let file = |path: &str| (path.to_owned(), (FILE, objects.blob(path.as_bytes())));
        let head: Files = ["a/b/target.ts", "untouched/deep/other.ts"]
            .map(file)
            .into();
        let tree = objects.tree(&head);
        let index: Files = [file("a/b/target.ts"), file("new/added.ts")].into();
        objects.opened();
        let found = compared_to_index(&objects, &[tree], &index_of(&index));
        let paths: Vec<&str> = found.iter().map(|version| version.path.as_str()).collect();
        assert_eq!(paths, ["new/added.ts"]);
        assert_eq!(objects.opened().len(), 3);
    }
}
