mod added;

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use gix::ObjectId;
use gix::bstr::{BStr, BString};
use gix::index::entry::{Mode, Stage};
use gix::objs::Tree;
use gix::objs::tree::Entry;
use rayon::prelude::{IntoParallelRefIterator, ParallelIterator};
use serde::{Deserialize, Serialize};
use tracing::info_span;

use crate::detector::{Detector, Part};
use crate::finding::Finding;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum GitSource {
    History {
        #[serde(default)]
        bases: Vec<String>,
        head: String,
    },
    Staged,
    Snapshot {
        revision: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Version {
    path: String,
    blob: ObjectId,
    parents: Vec<ObjectId>,
}

struct Change {
    version: Version,
    commit: Option<ObjectId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedText {
    pub path: String,
    pub text: String,
    pub added: Vec<(usize, usize)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Message {
    pub commit: String,
    pub text: String,
}

pub struct Changes {
    repository: gix::ThreadSafeRepository,
    all: Vec<Change>,
    commits: Option<Vec<ObjectId>>,
}

type Parents = HashMap<ObjectId, Vec<ObjectId>>;

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const PATCH: [&str; 5] = ["-p", "--no-ext-diff", "--no-textconv", "--no-renames", "--"];
const BYTE_ORDER_MARK: &[u8] = "\u{feff}".as_bytes();
const BINARY_PROBE: usize = 8_000;
const SHORT: usize = 12;

fn commit_of(repository: &gix::Repository, revision: &str) -> Result<ObjectId> {
    Ok(repository
        .rev_parse_single(revision)
        .with_context(|| format!("unknown revision {revision:?}"))?
        .object()?
        .peel_to_commit()
        .with_context(|| format!("{revision:?} is not a commit"))?
        .id)
}

fn tree_of(repository: &gix::Repository, commit: ObjectId) -> Result<ObjectId> {
    Ok(repository.find_commit(commit)?.tree_id()?.detach())
}

fn joined(prefix: &str, name: &[u8]) -> String {
    let name = String::from_utf8_lossy(name);
    if prefix.is_empty() {
        name.into_owned()
    } else {
        format!("{prefix}/{name}")
    }
}

fn is_partial(repository: &gix::Repository) -> bool {
    let config = repository.config_snapshot();
    config.string("extensions.partialClone").is_some()
        || config
            .plumbing()
            .sections_by_name("remote")
            .into_iter()
            .flatten()
            .any(|remote| {
                remote.contains_value_name("promisor")
                    || remote.contains_value_name("partialCloneFilter")
            })
}

fn let_git_fetch(repository: &gix::Repository, command: &[&str]) -> Result<()> {
    if !is_partial(repository) {
        return Ok(());
    }
    let output = Command::new("git")
        .args(command)
        .args(PATCH)
        .current_dir(repository.workdir().unwrap_or_else(|| repository.git_dir()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(std::process::Child::wait_with_output)
        .context("git could not start")?;
    if !output.status.success() {
        bail!(
            "git could not fetch the files that this partial clone lacks: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

fn changed_blobs(
    repository: &gix::Repository,
    parents: &[ObjectId],
    tree: ObjectId,
    prefix: &str,
    out: &mut Vec<Version>,
) -> Result<()> {
    if parents.contains(&tree) {
        return Ok(());
    }
    let before = parents
        .iter()
        .map(|parent| decode_tree(repository, *parent))
        .collect::<Result<Vec<_>>>()?;
    for entry in repository.find_tree(tree)?.decode()?.entries {
        let is_tree = entry.mode.is_tree();
        if !is_tree && !entry.mode.is_blob() {
            continue;
        }
        let parents: Vec<ObjectId> = before
            .iter()
            .filter_map(|tree| find_tree_entry(tree, entry.filename, is_tree))
            .filter(|previous| is_tree || previous.mode.is_blob())
            .map(|previous| previous.oid)
            .collect();
        let id = entry.oid.to_owned();
        if parents.contains(&id) {
            continue;
        }
        let path = joined(prefix, entry.filename);
        if is_tree {
            changed_blobs(repository, &parents, id, &path, out)?;
        } else {
            out.push(Version {
                path,
                blob: id,
                parents,
            });
        }
    }
    Ok(())
}

fn range_of(
    repository: &gix::Repository,
    base: Option<ObjectId>,
    head: ObjectId,
) -> Result<Parents> {
    let shallow = repository.shallow_commits()?;
    let mut range = Parents::new();
    for info in repository.rev_walk([head]).with_hidden(base).all()? {
        let commit = info?.id;
        let parents: Vec<ObjectId> = repository
            .find_commit(commit)?
            .parent_ids()
            .map(gix::Id::detach)
            .collect();
        let is_cut = shallow
            .as_ref()
            .is_some_and(|cut| cut.binary_search(&commit).is_ok());
        if is_cut && !parents.is_empty() {
            bail!(
                "this shallow clone has no history before commit {}, so the lines that the commit \
                 adds are unknown. Run git fetch --unshallow",
                commit.to_hex_with_len(SHORT)
            );
        }
        range.insert(commit, parents);
    }
    Ok(range)
}

fn oldest_first(head: ObjectId, range: &Parents) -> Vec<ObjectId> {
    let mut children: HashMap<ObjectId, usize> = HashMap::new();
    for parent in range.values().flatten() {
        *children.entry(*parent).or_default() += 1;
    }
    let mut order = Vec::with_capacity(range.len());
    let mut next = vec![head];
    while let Some(commit) = next.pop() {
        let Some(parents) = range.get(&commit) else {
            continue;
        };
        order.push(commit);
        for parent in parents {
            let left = children.entry(*parent).or_default();
            *left -= 1;
            if *left == 0 {
                next.push(*parent);
            }
        }
    }
    order.reverse();
    order
}

fn history(
    shared: &gix::ThreadSafeRepository,
    bases: &[String],
    head: &str,
) -> Result<(Vec<Change>, Vec<ObjectId>)> {
    let repository = shared.to_thread_local();
    let head = commit_of(&repository, head)?;
    let base = bases
        .iter()
        .find_map(|base| commit_of(&repository, base).ok());
    let range = range_of(&repository, base, head)?;
    let ends: Vec<String> = std::iter::once(head.to_string())
        .chain(base.map(|base| format!("^{base}")))
        .collect();
    let mut log = vec!["-c", "log.showRoot=true", "log", "--format=", "-m"];
    log.extend(ends.iter().map(String::as_str));
    let_git_fetch(&repository, &log)?;
    let commits = oldest_first(head, &range);
    let changed = commits
        .par_iter()
        .map_init(
            || shared.to_thread_local(),
            |repository, commit| {
                let parents = range[commit]
                    .iter()
                    .map(|parent| tree_of(repository, *parent))
                    .collect::<Result<Vec<_>>>()?;
                let tree = tree_of(repository, *commit)?;
                let mut versions = Vec::new();
                changed_blobs(repository, &parents, tree, "", &mut versions)?;
                Ok(versions)
            },
        )
        .collect::<Result<Vec<_>>>()?;
    let mut seen = HashSet::new();
    let mut changes = Vec::new();
    for (commit, versions) in commits.iter().zip(changed) {
        for version in versions {
            if seen.insert(version.clone()) {
                changes.push(Change {
                    version,
                    commit: Some(*commit),
                });
            }
        }
    }
    Ok((changes, commits))
}

const fn uncommitted(version: Version) -> Change {
    Change {
        version,
        commit: None,
    }
}

fn snapshot(repository: &gix::Repository, revision: &str) -> Result<Vec<Change>> {
    let commit = commit_of(repository, revision)?;
    let_git_fetch(repository, &["diff", EMPTY_TREE, &commit.to_string()])?;
    let mut versions = Vec::new();
    let tree = tree_of(repository, commit)?;
    changed_blobs(repository, &[], tree, "", &mut versions)?;
    Ok(versions.into_iter().map(uncommitted).collect())
}

fn compare_tree_entry(entry: &Entry, name: &[u8], is_tree: bool) -> Ordering {
    let left = entry.filename.as_slice();
    let common = left.len().min(name.len());
    match left[..common].cmp(&name[..common]) {
        Ordering::Equal => {
            let next_left = left
                .get(common)
                .copied()
                .or_else(|| entry.mode.is_tree().then_some(b'/'));
            let next_right = name
                .get(common)
                .copied()
                .or_else(|| is_tree.then_some(b'/'));
            next_left.cmp(&next_right)
        }
        other => other,
    }
}

fn find_tree_entry<'a>(tree: &'a Tree, name: &[u8], is_tree: bool) -> Option<&'a Entry> {
    let index = tree
        .entries
        .binary_search_by(|entry| compare_tree_entry(entry, name, is_tree))
        .ok()?;
    tree.entries.get(index)
}

fn decode_tree(repository: &gix::Repository, id: ObjectId) -> Result<Tree> {
    Ok(repository.find_tree(id)?.decode()?.into())
}

struct TreeCache<'a> {
    repository: &'a gix::Repository,
    trees: HashMap<BString, Option<Tree>>,
}

impl<'a> TreeCache<'a> {
    fn new(repository: &'a gix::Repository, root_tree: ObjectId) -> Result<Self> {
        let mut trees = HashMap::new();
        trees.insert(
            BString::default(),
            Some(decode_tree(repository, root_tree)?),
        );
        Ok(Self { repository, trees })
    }

    fn ensure_dir(&mut self, dir: &BStr) -> Result<()> {
        if self.trees.contains_key(dir) {
            return Ok(());
        }
        let (parent_dir, segment) = match dir.iter().rposition(|byte| *byte == b'/') {
            Some(slash) => (BStr::new(&dir[..slash]), &dir[slash + 1..]),
            None => (BStr::new(b""), dir),
        };
        self.ensure_dir(parent_dir)?;
        let child_oid = self
            .trees
            .get(parent_dir)
            .and_then(Option::as_ref)
            .and_then(|parent| find_tree_entry(parent, segment, true))
            .filter(|entry| entry.mode.is_tree())
            .map(|entry| entry.oid);
        let loaded = child_oid
            .map(|oid| decode_tree(self.repository, oid))
            .transpose()?;
        self.trees.insert(dir.to_owned(), loaded);
        Ok(())
    }

    fn blob_oid(&mut self, path: &BStr) -> Result<Option<ObjectId>> {
        let (parent_dir, name) = match path.iter().rposition(|byte| *byte == b'/') {
            Some(slash) => (BStr::new(&path[..slash]), &path[slash + 1..]),
            None => (BStr::new(b""), path),
        };
        self.ensure_dir(parent_dir)?;
        Ok(self
            .trees
            .get(parent_dir)
            .and_then(Option::as_ref)
            .and_then(|parent| find_tree_entry(parent, name, false))
            .filter(|entry| entry.mode.is_blob())
            .map(|entry| entry.oid))
    }
}

fn staged(repository: &gix::Repository) -> Result<Vec<Change>> {
    let mut parents: Vec<ObjectId> = repository
        .head()?
        .try_into_peeled_id()?
        .map(gix::Id::detach)
        .into_iter()
        .collect();
    let merging = repository.git_dir().join("MERGE_HEAD");
    if merging.exists() {
        for line in std::fs::read_to_string(&merging)?.lines() {
            parents.push(commit_of(repository, line)?);
        }
    }
    for parent in &parents {
        let_git_fetch(repository, &["diff", "--cached", &parent.to_string()])?;
    }
    let mut trees = parents
        .into_iter()
        .map(|parent| TreeCache::new(repository, tree_of(repository, parent)?))
        .collect::<Result<Vec<_>>>()?;
    let index = repository.open_index()?;
    let mut changes = Vec::new();
    for entry in index.entries() {
        if entry.stage() != Stage::Unconflicted
            || !matches!(entry.mode, Mode::FILE | Mode::FILE_EXECUTABLE)
        {
            continue;
        }
        let path = entry.path(&index);
        let parents: Vec<ObjectId> = trees
            .iter_mut()
            .filter_map(|trees| trees.blob_oid(path).transpose())
            .collect::<Result<_>>()?;
        if !parents.contains(&entry.id) {
            changes.push(uncommitted(Version {
                path: path.to_string(),
                blob: entry.id,
                parents,
            }));
        }
    }
    Ok(changes)
}

fn content(repository: &gix::Repository, blob: ObjectId) -> Result<Vec<u8>> {
    let mut data = repository.find_object(blob)?.detach().data;
    if data.starts_with(BYTE_ORDER_MARK) {
        data.drain(..BYTE_ORDER_MARK.len());
    }
    Ok(data)
}

struct Added {
    text: Vec<u8>,
    ranges: Vec<Range<usize>>,
}

impl Added {
    fn of(repository: &gix::Repository, version: &Version) -> Result<Self> {
        let text = content(repository, version.blob)?;
        let mut ranges: Vec<Range<usize>> = std::iter::once(0..text.len()).collect();
        for parent in &version.parents {
            let old = content(repository, *parent)?;
            if !old[..old.len().min(BINARY_PROBE)].contains(&0) {
                ranges = added::intersection(&ranges, &added::additions(&old, &text));
            }
        }
        Ok(Self { text, ranges })
    }

    fn below_lines(&self) -> impl Iterator<Item = (Range<usize>, usize)> {
        let (mut at, mut above) = (0, 0);
        self.ranges.iter().map(move |range| {
            above += added::newlines(&self.text[at..range.start]);
            at = range.start;
            (range.clone(), above)
        })
    }

    fn lines(&self) -> Vec<(usize, usize)> {
        self.below_lines()
            .map(|(range, above)| {
                let text = &self.text[range];
                let text = text.strip_suffix(b"\n").unwrap_or(text);
                (above + 1, above + 1 + added::newlines(text))
            })
            .collect()
    }
}

impl Changes {
    pub fn read(root: &Path, source: &GitSource) -> Result<Self> {
        let _span = info_span!("h56m.read_changes", "h56m.source" = ?source).entered();
        let shared = gix::ThreadSafeRepository::open(root)?;
        let (all, commits) = match source {
            GitSource::History { bases, head } => {
                let (changes, commits) = history(&shared, bases, head)?;
                (changes, Some(commits))
            }
            GitSource::Staged => (staged(&shared.to_thread_local())?, None),
            GitSource::Snapshot { revision } => {
                (snapshot(&shared.to_thread_local(), revision)?, None)
            }
        };
        Ok(Self {
            repository: shared,
            all,
            commits,
        })
    }

    #[must_use]
    pub fn paths(&self) -> BTreeSet<&str> {
        self.all
            .iter()
            .map(|change| change.version.path.as_str())
            .collect()
    }

    #[must_use]
    pub fn commits(&self) -> Option<usize> {
        self.commits.as_ref().map(Vec::len)
    }

    pub fn messages(&self) -> Result<Vec<Message>> {
        let _span = info_span!("h56m.commit_messages", "h56m.commits" = self.commits()).entered();
        let repository = self.repository.to_thread_local();
        self.commits
            .iter()
            .flatten()
            .map(|commit| {
                Ok(Message {
                    commit: commit.to_string(),
                    text: String::from_utf8_lossy(repository.find_commit(*commit)?.message_raw()?)
                        .into_owned(),
                })
            })
            .collect()
    }

    fn each<T: Send>(
        &self,
        paths: &HashSet<&str>,
        read: impl Fn(&Change, &Added) -> Result<T> + Sync,
    ) -> Result<Vec<T>> {
        let chosen: Vec<&Change> = self
            .all
            .iter()
            .filter(|change| paths.contains(change.version.path.as_str()))
            .collect();
        chosen
            .par_iter()
            .map_init(
                || self.repository.to_thread_local(),
                |repository, change| read(change, &Added::of(repository, &change.version)?),
            )
            .collect()
    }

    pub fn texts(&self, paths: &HashSet<&str>) -> Result<Vec<ChangedText>> {
        let _span = info_span!("h56m.changed_texts", "h56m.files" = paths.len()).entered();
        let mut texts = self.each(paths, |change, added| {
            Ok(ChangedText {
                path: change.version.path.clone(),
                text: String::from_utf8_lossy(&added.text).into_owned(),
                added: added.lines(),
                commit: change.commit.map(|commit| commit.to_string()),
            })
        })?;
        texts.retain(|text| !text.added.is_empty());
        Ok(texts)
    }
}

impl Detector {
    fn scan_change(&self, change: &Change, added: &Added) -> Result<Vec<Finding>> {
        let mut findings = Vec::new();
        for (range, above) in added.below_lines() {
            let found = self.scan_part(Part {
                path: &change.version.path,
                text: &added.text[range.clone()],
                file: &added.text,
            })?;
            findings.extend(found.into_iter().map(|finding| Finding {
                line: finding.line + above,
                end_line: finding.end_line + above,
                start_offset: finding.start_offset + range.start,
                end_offset: finding.end_offset + range.start,
                commit: change.commit.map(|commit| commit.to_string()),
                ..finding
            }));
        }
        Ok(findings)
    }

    pub fn scan_changes(&self, changes: &Changes, paths: &HashSet<&str>) -> Result<Vec<Finding>> {
        let _span = info_span!("h56m.scan_changes", "h56m.files" = paths.len()).entered();
        let found = changes.each(paths, |change, added| self.scan_change(change, added))?;
        let mut seen = HashSet::new();
        let mut findings: Vec<Finding> = found.into_iter().flatten().collect();
        findings.retain(|finding| {
            seen.insert((
                finding.path.clone(),
                finding.rule.clone(),
                finding.digest.clone(),
            ))
        });
        findings.sort_by(|left, right| {
            let position = |finding: &Finding| (finding.line, finding.column);
            left.path
                .cmp(&right.path)
                .then_with(|| position(left).cmp(&position(right)))
                .then_with(|| (&left.rule, &left.digest).cmp(&(&right.rule, &right.digest)))
        });
        Ok(findings)
    }

    pub fn scan_git(&self, root: &Path, source: &GitSource) -> Result<Vec<Finding>> {
        let changes = Changes::read(root, source)?;
        self.scan_changes(&changes, &changes.paths().into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::process::Command;

    use serde_json::json;

    use super::{Changes, GitSource, Message};
    use crate::detector::Detector;
    use crate::finding::digest_of;

    const TOKEN: &str = concat!("ghp", "_4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T");
    const PRESET: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/preset.toml");
    const NONE: [&str; 0] = [];

    fn git(root: &std::path::Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn repository() -> (tempfile::TempDir, String) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        git(root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("old.ts"), format!("const t = \"{TOKEN}\";\n")).unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "old"]);
        let base = git(root, &["rev-parse", "HEAD"]);
        (directory, base)
    }

    fn detector() -> Detector {
        Detector::new(&json!({ "extend": { "path": PRESET } }), []).unwrap()
    }

    #[test]
    fn history_covers_only_commits_after_the_first_base_that_resolves() {
        let (directory, base) = repository();
        let root = directory.path();
        std::fs::write(root.join("new.ts"), format!("const u = \"{TOKEN}\";\n")).unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "new"]);
        let head = git(root, &["rev-parse", "HEAD"]);
        let found = detector()
            .scan_git(
                root,
                &GitSource::History {
                    bases: vec!["origin/main".to_owned(), base],
                    head: "HEAD".to_owned(),
                },
            )
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "new.ts");
        assert_eq!(found[0].commit.as_deref(), Some(head.as_str()));
    }

    #[test]
    fn staged_and_snapshot_read_the_index_and_a_tree() {
        let (directory, _) = repository();
        let root = directory.path();
        std::fs::write(root.join("staged.ts"), format!("const s = \"{TOKEN}\";\n")).unwrap();
        git(root, &["add", "staged.ts"]);
        let staged = detector().scan_git(root, &GitSource::Staged).unwrap();
        assert_eq!(
            staged.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            ["staged.ts"]
        );
        let snapshot = detector()
            .scan_git(
                root,
                &GitSource::Snapshot {
                    revision: "HEAD".to_owned(),
                },
            )
            .unwrap();
        assert_eq!(
            snapshot.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            ["old.ts"]
        );
    }

    fn commit(root: &std::path::Path, name: &str, text: &str) -> String {
        std::fs::write(root.join(name), text).unwrap();
        git(root, &["add", name]);
        git(root, &["commit", "-q", "-m", name]);
        git(root, &["rev-parse", "HEAD"])
    }

    fn paths(found: &[crate::finding::Finding]) -> Vec<&str> {
        found.iter().map(|finding| finding.path.as_str()).collect()
    }

    #[test]
    fn history_without_a_base_covers_every_commit() {
        let (directory, _) = repository();
        let root = directory.path();
        commit(root, "new.ts", &format!("const u = \"{TOKEN}\";\n"));
        let found = detector()
            .scan_git(
                root,
                &GitSource::History {
                    bases: Vec::new(),
                    head: "HEAD".to_owned(),
                },
            )
            .unwrap();
        assert_eq!(paths(&found), ["new.ts", "old.ts"]);
    }

    #[test]
    fn a_secret_kept_across_commits_is_reported_once_per_file() {
        let (directory, base) = repository();
        let root = directory.path();
        commit(root, "a.ts", &format!("const a = \"{TOKEN}\";\n"));
        commit(root, "a.ts", &format!("// moved\nconst a = \"{TOKEN}\";\n"));
        let found = detector()
            .scan_git(
                root,
                &GitSource::History {
                    bases: vec![base],
                    head: "HEAD".to_owned(),
                },
            )
            .unwrap();
        assert_eq!(paths(&found), ["a.ts"]);
    }

    #[test]
    fn a_file_found_by_its_name_has_the_digest_of_each_version() {
        let keys = json!({ "rules": [{ "id": "key-file", "path": "\\.key$" }] });
        let (directory, base) = repository();
        let root = directory.path();
        let first = "one\ntwo\nthree\n";
        let second = "1\ntwo\n3\n";
        commit(root, "a.key", first);
        commit(root, "a.key", second);
        let source = GitSource::History {
            bases: vec![base],
            head: "HEAD".to_owned(),
        };
        let found = Detector::new(&keys, [])
            .unwrap()
            .scan_git(root, &source)
            .unwrap();
        let digests: BTreeSet<&str> = found
            .iter()
            .map(|finding| finding.digest.as_str())
            .collect();
        assert_eq!(found.len(), 2);
        assert_eq!(
            digests,
            BTreeSet::from([
                digest_of(first.as_bytes()).as_str(),
                digest_of(second.as_bytes()).as_str()
            ])
        );
    }

    #[test]
    fn a_removed_secret_still_shows_in_history_but_not_in_the_tree() {
        let (directory, base) = repository();
        let root = directory.path();
        let added = commit(root, "a.ts", &format!("const a = \"{TOKEN}\";\n"));
        commit(root, "a.ts", "const a = process.env.TOKEN;\n");
        let history = detector()
            .scan_git(
                root,
                &GitSource::History {
                    bases: vec![base],
                    head: "HEAD".to_owned(),
                },
            )
            .unwrap();
        assert_eq!(paths(&history), ["a.ts"]);
        assert_eq!(history[0].commit.as_deref(), Some(added.as_str()));
        let tree = detector()
            .scan_git(
                root,
                &GitSource::Snapshot {
                    revision: "HEAD".to_owned(),
                },
            )
            .unwrap();
        assert_eq!(paths(&tree), ["old.ts"]);
    }

    fn history_from(root: &std::path::Path, base: String) -> Vec<crate::finding::Finding> {
        detector()
            .scan_git(
                root,
                &GitSource::History {
                    bases: vec![base],
                    head: "HEAD".to_owned(),
                },
            )
            .unwrap()
    }

    #[test]
    fn history_reports_only_lines_that_the_commits_add() {
        let (directory, base) = repository();
        let root = directory.path();
        commit(
            root,
            "old.ts",
            &format!("// note\nconst t = \"{TOKEN}\";\n"),
        );
        assert_eq!(paths(&history_from(root, base)), NONE);
    }

    #[test]
    fn an_added_secret_keeps_its_line_and_column_in_the_file() {
        let (directory, base) = repository();
        let root = directory.path();
        commit(root, "a.ts", "a\nb\nc\n");
        commit(root, "a.ts", &format!("a\nb\nconst t = \"{TOKEN}\";\nc\n"));
        let found = history_from(root, base);
        assert_eq!(paths(&found), ["a.ts"]);
        assert_eq!((found[0].line, found[0].column), (3, 12));
        assert_eq!((found[0].end_line, found[0].end_column), (3, 51));
    }

    #[test]
    fn a_match_that_needs_an_unchanged_line_is_not_reported() {
        let detector = Detector::new(
            &json!({ "rules": [{
                "id": "paired-key",
                "regex": "key:\\n\"(\\w{12})\"",
                "keywords": ["key"]
            }] }),
            [],
        )
        .unwrap();
        let (directory, _) = repository();
        let root = directory.path();
        let base = commit(root, "pair.yml", "key:\n\"aaaaaaaaaaaa\"\n");
        commit(root, "pair.yml", "key:\n\"bbbbbbbbbbbb\"\n");
        let history = GitSource::History {
            bases: vec![base],
            head: "HEAD".to_owned(),
        };
        assert_eq!(paths(&detector.scan_git(root, &history).unwrap()), NONE);
        let tree = GitSource::Snapshot {
            revision: "HEAD".to_owned(),
        };
        assert_eq!(
            paths(&detector.scan_git(root, &tree).unwrap()),
            ["pair.yml"]
        );
    }

    #[test]
    fn staged_reports_only_lines_that_the_index_adds() {
        let (directory, _) = repository();
        let root = directory.path();
        std::fs::write(
            root.join("old.ts"),
            format!("const t = \"{TOKEN}\";\nconst u = 1;\n"),
        )
        .unwrap();
        git(root, &["add", "old.ts"]);
        assert_eq!(
            paths(&detector().scan_git(root, &GitSource::Staged).unwrap()),
            NONE
        );
    }

    fn staged_paths(root: &std::path::Path) -> Vec<String> {
        let found = detector().scan_git(root, &GitSource::Staged).unwrap();
        found.into_iter().map(|finding| finding.path).collect()
    }

    #[test]
    fn a_merge_adds_only_what_neither_side_has() {
        let (directory, _) = repository();
        let root = directory.path();
        git(root, &["checkout", "-q", "-b", "topic"]);
        commit(root, "topic.ts", "const topic = 1;\n");
        git(root, &["checkout", "-q", "main"]);
        let merged = commit(root, "main.ts", &format!("const m = \"{TOKEN}\";\n"));
        git(root, &["checkout", "-q", "topic"]);
        git(root, &["merge", "-q", "--no-commit", "main"]);
        assert_eq!(staged_paths(root), NONE);
        std::fs::write(root.join("topic.ts"), format!("const n = \"{TOKEN}\";\n")).unwrap();
        git(root, &["add", "topic.ts"]);
        assert_eq!(staged_paths(root), ["topic.ts"]);
        git(root, &["commit", "-q", "-m", "merge"]);
        assert_eq!(paths(&history_from(root, merged)), ["topic.ts"]);
    }

    #[test]
    fn a_file_in_place_of_a_link_or_a_submodule_is_new() {
        let (directory, base) = repository();
        let root = directory.path();
        let link = git(root, &["hash-object", "-w", "old.ts"]);
        for (mode, object) in [("160000", &base), ("120000", &link)] {
            let entry = format!("{mode},{object},thing");
            git(root, &["update-index", "--add", "--cacheinfo", &entry]);
            git(root, &["commit", "-q", "-m", "not a file"]);
            let before = git(root, &["rev-parse", "HEAD"]);
            git(root, &["rm", "-q", "--cached", "thing"]);
            std::fs::copy(root.join("old.ts"), root.join("thing")).unwrap();
            git(root, &["add", "thing"]);
            assert_eq!(staged_paths(root), ["thing"], "{mode}");
            git(root, &["commit", "-q", "-m", "a file"]);
            assert_eq!(paths(&history_from(root, before)), ["thing"], "{mode}");
            git(root, &["rm", "-q", "thing"]);
        }
    }

    fn cloned(origin: &std::path::Path, option: &str) -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        let url = format!("file://{}", origin.display());
        git(directory.path(), &["clone", "-q", option, &url, "."]);
        directory
    }

    fn every_commit() -> GitSource {
        GitSource::History {
            bases: Vec::new(),
            head: "HEAD".to_owned(),
        }
    }

    #[test]
    fn a_message_is_read_in_any_encoding_and_only_commits_have_one() {
        let (directory, base) = repository();
        let root = directory.path();
        std::fs::write(root.join("message"), b"caf\xe9\n\nbody\n").unwrap();
        let latin = "i18n.commitEncoding=ISO-8859-1";
        git(
            root,
            &[
                "-c",
                latin,
                "commit",
                "-q",
                "--allow-empty",
                "-F",
                "message",
            ],
        );
        let history = GitSource::History {
            bases: vec![base],
            head: "HEAD".to_owned(),
        };
        let messages = |source| Changes::read(root, source).unwrap().messages().unwrap();
        assert_eq!(
            messages(&history),
            [Message {
                commit: git(root, &["rev-parse", "HEAD"]),
                text: "caf\u{fffd}\n\nbody\n".to_owned(),
            }]
        );
        assert_eq!(messages(&GitSource::Staged), []);
    }

    #[test]
    fn a_shallow_clone_scans_only_commits_whose_parents_it_has() {
        let (origin, _) = repository();
        commit(origin.path(), "a.ts", &format!("const a = \"{TOKEN}\";\n"));
        commit(origin.path(), "b.ts", &format!("const b = \"{TOKEN}\";\n"));
        let clone = cloned(origin.path(), "--depth=2");
        let root = clone.path();
        assert_eq!(paths(&history_from(root, "HEAD~1".to_owned())), ["b.ts"]);
        let refusal = detector().scan_git(root, &every_commit()).unwrap_err();
        assert!(
            refusal.to_string().contains("git fetch --unshallow"),
            "{refusal}"
        );
        git(root, &["fetch", "-q", "--unshallow"]);
        let found = detector().scan_git(root, &every_commit()).unwrap();
        assert_eq!(paths(&found), ["a.ts", "b.ts", "old.ts"]);
    }

    #[test]
    fn a_partial_clone_says_when_it_cannot_fetch() {
        let (origin, _) = repository();
        git(origin.path(), &["config", "uploadpack.allowFilter", "true"]);
        commit(origin.path(), "old.ts", "const t = 1;\n");
        let clone = cloned(origin.path(), "--filter=blob:none");
        drop(origin);
        let refusal = detector()
            .scan_git(clone.path(), &every_commit())
            .unwrap_err();
        assert!(
            refusal
                .to_string()
                .contains("git could not fetch the files that this partial clone lacks"),
            "{refusal}"
        );
    }

    #[test]
    fn staged_ignores_edits_that_are_not_added() {
        let (directory, _) = repository();
        let root = directory.path();
        std::fs::write(
            root.join("unstaged.ts"),
            format!("const u = \"{TOKEN}\";\n"),
        )
        .unwrap();
        std::fs::write(root.join("old.ts"), "const t = 1;\n").unwrap();
        let staged = detector().scan_git(root, &GitSource::Staged).unwrap();
        assert_eq!(paths(&staged), NONE);
    }

    #[test]
    fn a_snapshot_reads_the_given_revision() {
        let (directory, base) = repository();
        let root = directory.path();
        commit(root, "old.ts", "const t = 1;\n");
        let at_base = detector()
            .scan_git(root, &GitSource::Snapshot { revision: base })
            .unwrap();
        assert_eq!(paths(&at_base), ["old.ts"]);
    }

    #[test]
    fn an_unknown_revision_is_an_error() {
        let (directory, _) = repository();
        let root = directory.path();
        let missing = GitSource::Snapshot {
            revision: "no-such-branch".to_owned(),
        };
        assert!(detector().scan_git(root, &missing).is_err());
        let head = GitSource::History {
            bases: Vec::new(),
            head: "no-such-branch".to_owned(),
        };
        assert!(detector().scan_git(root, &head).is_err());
    }

    #[test]
    fn a_directory_that_is_not_a_repository_is_an_error() {
        let directory = tempfile::tempdir().unwrap();
        assert!(
            detector()
                .scan_git(directory.path(), &GitSource::Staged)
                .is_err()
        );
    }

    #[test]
    fn the_source_deserializes_from_its_tagged_json() {
        let parsed: Vec<GitSource> = serde_json::from_value(json!([
            { "type": "history", "head": "HEAD" },
            { "type": "history", "bases": ["origin/main"], "head": "HEAD" },
            { "type": "staged" },
            { "type": "snapshot", "revision": "main" }
        ]))
        .unwrap();
        assert_eq!(
            parsed,
            [
                GitSource::History {
                    bases: Vec::new(),
                    head: "HEAD".to_owned()
                },
                GitSource::History {
                    bases: vec!["origin/main".to_owned()],
                    head: "HEAD".to_owned()
                },
                GitSource::Staged,
                GitSource::Snapshot {
                    revision: "main".to_owned()
                }
            ]
        );
    }

    #[test]
    fn staged_scans_only_changed_blob_in_deep_subdirectory() {
        let (directory, _) = repository();
        let root = directory.path();
        for (relative, body) in [
            ("a/b/c/keep.ts", format!("const k = \"{TOKEN}\";\n")),
            ("a/b/c/edit.ts", "const e = 1;\n".to_owned()),
            ("x/y/z/untouched.ts", format!("const u = \"{TOKEN}\";\n")),
            ("foo-bar", "const dash = 1;\n".to_owned()),
            ("foo/sub.ts", "const sub = 1;\n".to_owned()),
        ] {
            let full = root.join(relative);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, body).unwrap();
        }
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "deep tree"]);

        std::fs::write(
            root.join("a/b/c/edit.ts"),
            format!("const e = 1;\nconst s = \"{TOKEN}\";\n"),
        )
        .unwrap();
        std::fs::write(
            root.join("foo/sub.ts"),
            format!("const sub = 1;\nconst s = \"{TOKEN}\";\n"),
        )
        .unwrap();
        let added = root.join("new/deep/dir/added.ts");
        std::fs::create_dir_all(added.parent().unwrap()).unwrap();
        std::fs::write(&added, format!("const n = \"{TOKEN}\";\n")).unwrap();
        std::fs::write(
            root.join("x/y/z/unstaged.ts"),
            format!("const unstaged = \"{TOKEN}\";\n"),
        )
        .unwrap();
        git(
            root,
            &[
                "add",
                "a/b/c/edit.ts",
                "foo/sub.ts",
                "new/deep/dir/added.ts",
            ],
        );

        let found = detector().scan_git(root, &GitSource::Staged).unwrap();
        assert_eq!(
            paths(&found),
            ["a/b/c/edit.ts", "foo/sub.ts", "new/deep/dir/added.ts"]
        );
    }

    #[test]
    fn head_tree_cache_expands_only_queried_parent_directories() {
        let (directory, _) = repository();
        let root = directory.path();
        for relative in ["a/b/c/target.ts", "untouched/deep/nested/other.ts"] {
            let full = root.join(relative);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, "const x = 1;\n").unwrap();
        }
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "nested"]);

        let repo = gix::open(root).unwrap();
        let head = super::commit_of(&repo, "HEAD").unwrap();
        let root_tree = super::tree_of(&repo, head).unwrap();
        let mut cache = super::TreeCache::new(&repo, root_tree).unwrap();

        let target_oid = cache
            .blob_oid(gix::bstr::BStr::new(b"a/b/c/target.ts"))
            .unwrap();
        assert!(target_oid.is_some());
        assert!(cache.trees.contains_key(gix::bstr::BStr::new(b"a/b/c")));
        assert!(!cache.trees.contains_key(gix::bstr::BStr::new(b"untouched")));
        assert!(
            !cache
                .trees
                .contains_key(gix::bstr::BStr::new(b"untouched/deep"))
        );
        assert!(
            !cache
                .trees
                .contains_key(gix::bstr::BStr::new(b"untouched/deep/nested"))
        );
    }

    #[test]
    fn parallel_scan_returns_findings_in_deterministic_order() {
        fn assert_sync<T: Sync>() {}
        assert_sync::<Detector>();

        let detector = Detector::new(
            &json!({
                "rules": [
                    {
                        "id": "zeta-rule",
                        "regex": "(pair_[a-z0-9]{12}_ext)",
                        "keywords": ["pair_"]
                    },
                    {
                        "id": "alpha-rule",
                        "regex": "(pair_[a-z0-9]{12})",
                        "keywords": ["pair_"]
                    }
                ]
            }),
            [],
        )
        .unwrap();
        let (directory, _) = repository();
        let root = directory.path();
        for index in 0..16usize {
            let relative = format!("dir-{index:02}/file.ts");
            let full = root.join(&relative);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(
                full,
                format!(
                    "const a = \"pair_abcd1234ef{index:02}_ext\";\nconst b = \"pair_zyxw9876vu{index:02}_ext\";\n"
                ),
            )
            .unwrap();
        }
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "many blobs"]);

        let snapshot = GitSource::Snapshot {
            revision: "HEAD".to_owned(),
        };
        let keys = |findings: Vec<crate::finding::Finding>| -> Vec<(String, usize, usize, String)> {
            findings
                .into_iter()
                .map(|finding| (finding.path, finding.line, finding.column, finding.rule))
                .collect()
        };
        let baseline = keys(detector.scan_git(root, &snapshot).unwrap());
        assert_eq!(baseline.len(), 16 * 2 * 2);
        let mut sorted = baseline.clone();
        sorted.sort();
        assert_eq!(baseline, sorted);
        for _ in 0..5 {
            assert_eq!(keys(detector.scan_git(root, &snapshot).unwrap()), baseline);
        }
    }
}
