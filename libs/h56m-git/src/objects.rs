use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use gix::ObjectId;
use gix::objs::{Data, Find, Kind};

pub const FILE: &str = "100644";
pub const LINK: &str = "120000";
const FOLDER: &str = "40000";

#[derive(Default)]
pub struct Objects {
    stored: RefCell<HashMap<ObjectId, (Kind, Vec<u8>)>>,
    opened: RefCell<Vec<ObjectId>>,
}

pub type Files = BTreeMap<String, (&'static str, ObjectId)>;

impl Find for Objects {
    fn try_find<'a>(
        &self,
        id: &gix::oid,
        buffer: &'a mut Vec<u8>,
    ) -> gix::error::Result<Option<Data<'a>>> {
        self.opened.borrow_mut().push(id.to_owned());
        let stored = self.stored.borrow();
        let Some((kind, bytes)) = stored.get(id) else {
            return Ok(None);
        };
        buffer.clone_from(bytes);
        Ok(Some(Data::new(buffer, *kind, gix::hash::Kind::Sha1)))
    }
}

impl Objects {
    fn write(&self, kind: Kind, bytes: Vec<u8>) -> ObjectId {
        let id = gix::objs::compute_hash(gix::hash::Kind::Sha1, kind, &bytes).unwrap();
        self.stored.borrow_mut().insert(id, (kind, bytes));
        id
    }

    pub fn blob(&self, text: &[u8]) -> ObjectId {
        self.write(Kind::Blob, text.to_vec())
    }

    pub fn tree(&self, files: &Files) -> ObjectId {
        let mut entries: BTreeMap<String, (&str, &str, ObjectId)> = BTreeMap::new();
        let mut folders: BTreeMap<&str, Files> = BTreeMap::new();
        for (path, file) in files {
            if let Some((folder, rest)) = path.split_once('/') {
                let folder = folders.entry(folder).or_default();
                folder.insert(rest.to_owned(), *file);
            } else {
                entries.insert(path.clone(), (path, file.0, file.1));
            }
        }
        for (name, files) in &folders {
            entries.insert(format!("{name}/"), (name, FOLDER, self.tree(files)));
        }
        let mut bytes = Vec::new();
        for (name, mode, id) in entries.values() {
            bytes.extend(format!("{mode} {name}\0").bytes());
            bytes.extend(id.as_slice());
        }
        self.write(Kind::Tree, bytes)
    }

    fn describe(&self, parents: &[ObjectId], seconds: usize) -> Vec<u8> {
        let tree = self.tree(&Files::new());
        let number = self.stored.borrow().len();
        let parents = parents.iter().map(|parent| format!("parent {parent}\n"));
        let parents: String = parents.collect();
        let time = format!("t <t@example.invalid> {seconds} +0000");
        format!("tree {tree}\n{parents}author {time}\ncommitter {time}\n\n{number}\n").into()
    }

    pub fn commit(&self, parents: &[ObjectId], seconds: usize) -> ObjectId {
        self.write(Kind::Commit, self.describe(parents, seconds))
    }

    pub fn replace(&self, commit: ObjectId, parents: &[ObjectId]) {
        let replacement = (Kind::Commit, self.describe(parents, 0));
        self.stored.borrow_mut().insert(commit, replacement);
    }

    pub fn opened(&self) -> Vec<ObjectId> {
        self.opened.take()
    }
}
