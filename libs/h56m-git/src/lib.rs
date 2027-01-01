mod added;
mod commits;
mod contents;
mod files;
#[cfg(test)]
mod objects;
mod repository;

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
use gix::bstr::ByteSlice;
use gix::index::entry::{Mode, Stage};
use gix::{ObjectId, Repository, ThreadSafeRepository};
use rayon::prelude::{IndexedParallelIterator, IntoParallelRefIterator, ParallelIterator};
use serde::Deserialize;
use tracing::info_span;

use commits::{Commits, Described, Step};
use contents::{Added, Contents};
use files::Version;
use repository::{caught, commit_of, head_of, let_git_fetch};

const LEAST_PER_JOB: usize = 8;
const TREES_HELD: usize = 4 * 1_024 * 1_024;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum GitSource {
    History { base: Option<String>, head: String },
    Staged,
}

struct Change {
    version: Version,
    commit: Option<ObjectId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedText {
    pub path: String,
    pub text: String,
    pub added: Vec<(usize, usize)>,
    pub commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub commit: String,
    pub text: String,
}

pub struct Addition<'a> {
    change: &'a Change,
    added: &'a Added,
}

impl Addition<'_> {
    #[must_use]
    pub fn path(&self) -> &str {
        &self.change.version.path
    }

    #[must_use]
    pub fn commit(&self) -> Option<String> {
        self.change.commit.map(|commit| commit.to_string())
    }

    #[must_use]
    pub fn blob(&self) -> String {
        self.change.version.blob.to_string()
    }

    pub fn blocks(&self) -> impl Iterator<Item = (&[u8], usize)> {
        let blocks = self.added.below_lines();
        blocks.map(|(range, above)| (&self.added.text[range], above))
    }
}

pub struct Changes {
    repository: ThreadSafeRepository,
    all: Vec<Change>,
    commits: Option<Vec<Described>>,
}

fn changed_by(shared: &ThreadSafeRepository, steps: &[Step]) -> Result<Vec<Vec<Version>>> {
    let holding_trees = || {
        let mut repository = shared.to_thread_local();
        repository.object_cache_size_if_unset(TREES_HELD);
        repository
    };
    let mut changed = steps
        .par_iter()
        .rev()
        .with_min_len(LEAST_PER_JOB)
        .map_init(holding_trees, |repository, step| {
            files::changed(repository, step)
        })
        .collect::<Result<Vec<_>>>()?;
    changed.reverse();
    Ok(changed)
}

fn first_seen(order: &[ObjectId], changed: Vec<Vec<Version>>) -> Vec<Change> {
    let mut seen = HashSet::new();
    let versions = changed.iter().flatten();
    let is_first: Vec<bool> = versions.map(|version| seen.insert(version)).collect();
    let changes = order.iter().zip(changed).flat_map(|(commit, versions)| {
        versions.into_iter().map(|version| Change {
            version,
            commit: Some(*commit),
        })
    });
    changes
        .zip(is_first)
        .filter_map(|(change, is_first)| is_first.then_some(change))
        .collect()
}

fn let_git_fetch_history(
    repository: &Repository,
    base: Option<ObjectId>,
    head: ObjectId,
) -> Result<()> {
    let head = head.to_string();
    let base = base.map(|base| format!("^{base}"));
    let mut log = vec!["-c", "log.showRoot=true", "log", "--format=", "-m", &head];
    log.extend(base.as_deref());
    let_git_fetch(repository, &log)
}

fn history(
    shared: &ThreadSafeRepository,
    base: Option<&str>,
    head: &str,
) -> Result<(Vec<Change>, Vec<Described>)> {
    let repository = shared.to_thread_local();
    let head = commit_of(&repository, head)?;
    let base = base.and_then(|base| commit_of(&repository, base).ok());
    let shallow = repository.shallow_commits()?;
    let cut: Vec<ObjectId> = shallow.iter().flat_map(|cut| cut.iter().copied()).collect();
    let mut replacements = repository.objects.store_ref().replacements();
    let may_circle = replacements.next().is_some();
    let mut commits = Commits::new(&repository, &cut, may_circle);
    let range = commits.range(base, head)?;
    let order = commits.oldest_first(&range);
    let_git_fetch_history(&repository, base, head)?;
    let changed = changed_by(shared, &commits.steps(&order)?)?;
    Ok((first_seen(&order, changed), commits.described(&order)))
}

fn staged(repository: &Repository) -> Result<Vec<Change>> {
    let mut parents: Vec<ObjectId> = head_of(repository)?.into_iter().collect();
    let merging = repository.git_dir().join("MERGE_HEAD");
    if merging.exists() {
        for line in std::fs::read_to_string(&merging)?.lines() {
            parents.push(commit_of(repository, line)?);
        }
    }
    for parent in &parents {
        let_git_fetch(repository, &["diff", "--cached", &parent.to_string()])?;
    }
    let trees = parents
        .into_iter()
        .map(|parent| Ok(repository.find_commit(parent)?.tree_id()?.detach()))
        .collect::<Result<Vec<_>>>()?;
    let index = repository.index_or_empty()?;
    let entries = index
        .entries()
        .iter()
        .filter(|entry| {
            entry.stage() == Stage::Unconflicted
                && matches!(entry.mode, Mode::FILE | Mode::FILE_EXECUTABLE | Mode::DIR)
        })
        .map(|entry| (entry.path(&index), entry.id));
    let versions = files::staged(repository, &trees, entries)?;
    let changes = versions.into_iter().map(|version| Change {
        version,
        commit: None,
    });
    Ok(changes.collect())
}

impl Changes {
    pub fn read(root: &Path, source: &GitSource) -> Result<Self> {
        let _span = info_span!("h56m.read_changes", "h56m.source" = ?source).entered();
        caught(|| {
            let repository = repository::open(root)?;
            let (all, commits) = match source {
                GitSource::History { base, head } => {
                    let (changes, commits) = history(&repository, base.as_deref(), head)?;
                    (changes, Some(commits))
                }
                GitSource::Staged => (staged(&repository.to_thread_local())?, None),
            };
            Ok(Self {
                repository,
                all,
                commits,
            })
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
        let messages = self.commits.iter().flatten().map(|(commit, message)| {
            let message = message.as_ref().context("object parsing failed")?;
            Ok(Message {
                commit: commit.to_string(),
                text: message.to_str_lossy().into_owned(),
            })
        });
        messages.collect()
    }

    fn reading_order(&self, paths: &HashSet<&str>) -> Vec<(usize, &Change)> {
        let mut order: Vec<(usize, &Change)> = self
            .all
            .iter()
            .enumerate()
            .filter(|(_, change)| paths.contains(change.version.path.as_str()))
            .collect();
        order.sort_unstable_by_key(|(at, change)| (change.version.path.as_str(), Reverse(*at)));
        order
    }

    pub fn each<T: Send>(
        &self,
        paths: &HashSet<&str>,
        read: impl Fn(&Addition<'_>) -> Result<T> + Sync,
    ) -> Result<Vec<T>> {
        let mut found = caught(|| {
            self.reading_order(paths)
                .par_iter()
                .with_min_len(LEAST_PER_JOB)
                .map_init(
                    || Contents::new(self.repository.to_thread_local()),
                    |contents, (at, change)| {
                        let Version { blob, parents, .. } = &change.version;
                        let added = &contents.added(*blob, parents)?;
                        Ok((*at, read(&Addition { change, added })?))
                    },
                )
                .collect::<Result<Vec<_>>>()
        })?;
        found.sort_unstable_by_key(|(at, _)| *at);
        Ok(found.into_iter().map(|(_, read)| read).collect())
    }

    pub fn texts(&self, paths: &HashSet<&str>) -> Result<Vec<ChangedText>> {
        let _span = info_span!("h56m.changed_texts", "h56m.files" = paths.len()).entered();
        let mut texts = self.each(paths, |addition| {
            Ok(ChangedText {
                path: addition.path().to_owned(),
                text: addition.added.text.to_str_lossy().into_owned(),
                added: addition.added.lines(),
                commit: addition.commit(),
            })
        })?;
        texts.retain(|text| !text.added.is_empty());
        Ok(texts)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use anyhow::Result;
    use gix::bstr::ByteSlice;
    use serde_json::json;

    use super::{ChangedText, Changes, GitSource, Message};

    const MARK: &str = "the marked line";
    const NONE: [&str; 0] = [];

    fn git(root: &Path, args: &[&str]) -> String {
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
        std::fs::write(root.join("old.ts"), format!("const t = \"{MARK}\";\n")).unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "old"]);
        let base = git(root, &["rev-parse", "HEAD"]);
        (directory, base)
    }

    fn history(base: Option<String>) -> GitSource {
        GitSource::History {
            base,
            head: "HEAD".to_owned(),
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct Found {
        path: String,
        commit: Option<String>,
    }

    fn marked(root: &Path, source: &GitSource) -> Result<Vec<Found>> {
        let changes = Changes::read(root, source)?;
        let mut found = changes.each(&changes.paths().into_iter().collect(), |addition| {
            let mut blocks = addition.blocks();
            let is_marked = blocks.any(|(text, _)| text.contains_str(MARK));
            Ok(is_marked.then(|| Found {
                path: addition.path().to_owned(),
                commit: addition.commit(),
            }))
        })?;
        found.sort();
        Ok(found.into_iter().flatten().collect())
    }

    fn history_from(root: &Path, base: String) -> Vec<Found> {
        marked(root, &history(Some(base))).unwrap()
    }

    fn staged_paths(root: &Path) -> Vec<String> {
        let found = marked(root, &GitSource::Staged).unwrap();
        found.into_iter().map(|found| found.path).collect()
    }

    #[test]
    fn history_covers_only_commits_after_the_base() {
        let (directory, base) = repository();
        let root = directory.path();
        let head = commit(root, "new.ts", &format!("const u = \"{MARK}\";\n"));
        let found = history_from(root, base);
        assert_eq!(paths(&found), ["new.ts"]);
        assert_eq!(found[0].commit.as_deref(), Some(head.as_str()));
    }

    #[test]
    fn staged_reads_the_index() {
        let (directory, _) = repository();
        let root = directory.path();
        std::fs::write(root.join("staged.ts"), format!("const s = \"{MARK}\";\n")).unwrap();
        git(root, &["add", "staged.ts"]);
        assert_eq!(staged_paths(root), ["staged.ts"]);
    }

    #[test]
    fn a_repository_without_an_index_has_nothing_staged() {
        let directory = tempfile::tempdir().unwrap();
        git(directory.path(), &["init", "-q"]);
        assert_eq!(staged_paths(directory.path()), Vec::<String>::new());
    }

    fn commit(root: &Path, name: &str, text: &str) -> String {
        std::fs::write(root.join(name), text).unwrap();
        git(root, &["add", name]);
        git(root, &["commit", "-q", "-m", name]);
        git(root, &["rev-parse", "HEAD"])
    }

    fn paths(found: &[Found]) -> Vec<&str> {
        found.iter().map(|found| found.path.as_str()).collect()
    }

    #[test]
    fn history_without_a_base_covers_every_commit() {
        let (directory, _) = repository();
        let root = directory.path();
        commit(root, "new.ts", &format!("const u = \"{MARK}\";\n"));
        let found = marked(root, &history(None)).unwrap();
        assert_eq!(paths(&found), ["new.ts", "old.ts"]);
    }

    #[test]
    fn a_removed_line_still_shows_in_history() {
        let (directory, base) = repository();
        let root = directory.path();
        let added = commit(root, "a.ts", &format!("const a = \"{MARK}\";\n"));
        commit(root, "a.ts", "const a = process.env.TOKEN;\n");
        let found = history_from(root, base);
        assert_eq!(paths(&found), ["a.ts"]);
        assert_eq!(found[0].commit.as_deref(), Some(added.as_str()));
    }

    #[test]
    fn history_reports_only_lines_that_the_commits_add() {
        let (directory, base) = repository();
        let root = directory.path();
        commit(root, "old.ts", &format!("// note\nconst t = \"{MARK}\";\n"));
        assert_eq!(paths(&history_from(root, base)), NONE);
    }

    #[test]
    fn staged_reports_only_lines_that_the_index_adds() {
        let (directory, _) = repository();
        let root = directory.path();
        std::fs::write(
            root.join("old.ts"),
            format!("const t = \"{MARK}\";\nconst u = 1;\n"),
        )
        .unwrap();
        git(root, &["add", "old.ts"]);
        assert_eq!(staged_paths(root), NONE);
    }

    #[test]
    fn a_merge_adds_only_what_neither_side_has() {
        let (directory, _) = repository();
        let root = directory.path();
        git(root, &["checkout", "-q", "-b", "topic"]);
        commit(root, "topic.ts", "const topic = 1;\n");
        git(root, &["checkout", "-q", "main"]);
        let merged = commit(root, "main.ts", &format!("const m = \"{MARK}\";\n"));
        git(root, &["checkout", "-q", "topic"]);
        git(root, &["merge", "-q", "--no-commit", "main"]);
        assert_eq!(staged_paths(root), NONE);
        std::fs::write(root.join("topic.ts"), format!("const n = \"{MARK}\";\n")).unwrap();
        git(root, &["add", "topic.ts"]);
        assert_eq!(staged_paths(root), ["topic.ts"]);
        git(root, &["commit", "-q", "-m", "merge"]);
        assert_eq!(paths(&history_from(root, merged)), ["topic.ts"]);
    }

    #[test]
    fn a_file_in_place_of_a_link_or_a_submodule_is_new() {
        let (directory, base) = repository();
        let root = directory.path();
        std::fs::write(root.join("target"), MARK).unwrap();
        let link = git(root, &["hash-object", "-w", "target"]);
        for (mode, object) in [("160000", &base), ("120000", &link)] {
            let entry = format!("{mode},{object},thing");
            git(root, &["update-index", "--add", "--cacheinfo", &entry]);
            assert_eq!(staged_paths(root), NONE, "{mode}");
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

    fn cloned(origin: &Path, option: &str) -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        let url = format!("file://{}", origin.display());
        git(directory.path(), &["clone", "-q", option, &url, "."]);
        directory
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
        let messages =
            |source: &GitSource| Changes::read(root, source).unwrap().messages().unwrap();
        assert_eq!(
            messages(&history(Some(base))),
            [Message {
                commit: git(root, &["rev-parse", "HEAD"]),
                text: "caf\u{fffd}\n\nbody\n".to_owned(),
            }]
        );
        assert_eq!(messages(&GitSource::Staged), []);
    }

    #[test]
    fn a_replacement_that_closes_a_circle_does_not_list_a_commit_twice() {
        let (directory, base) = repository();
        let root = directory.path();
        let marked = commit(root, "a.ts", &format!("const a = \"{MARK}\";\n"));
        let head = commit(root, "b.ts", "const b = 1;\n");
        git(root, &["replace", &base, &head]);
        let changes = Changes::read(root, &history(None)).unwrap();
        let messages = changes.messages().unwrap();
        let listed: Vec<&str> = messages.iter().map(|one| one.commit.as_str()).collect();
        assert_eq!(listed, [&base, &marked, &head]);
    }

    #[test]
    fn a_shallow_clone_reads_only_commits_whose_parents_it_has() {
        let (origin, _) = repository();
        commit(origin.path(), "a.ts", &format!("const a = \"{MARK}\";\n"));
        commit(origin.path(), "b.ts", &format!("const b = \"{MARK}\";\n"));
        let clone = cloned(origin.path(), "--depth=2");
        let root = clone.path();
        assert_eq!(paths(&history_from(root, "HEAD~1".to_owned())), ["b.ts"]);
        let refusal = marked(root, &history(None)).unwrap_err();
        assert!(
            refusal.to_string().contains("git fetch --unshallow"),
            "{refusal}"
        );
        git(root, &["fetch", "-q", "--unshallow"]);
        let found = marked(root, &history(None)).unwrap();
        assert_eq!(paths(&found), ["a.ts", "b.ts", "old.ts"]);
    }

    #[test]
    fn a_partial_clone_says_when_it_cannot_fetch() {
        let (origin, _) = repository();
        git(origin.path(), &["config", "uploadpack.allowFilter", "true"]);
        commit(origin.path(), "old.ts", "const t = 1;\n");
        let clone = cloned(origin.path(), "--filter=blob:none");
        drop(origin);
        let refusal = marked(clone.path(), &history(None)).unwrap_err();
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
        std::fs::write(root.join("unstaged.ts"), format!("const u = \"{MARK}\";\n")).unwrap();
        std::fs::write(root.join("old.ts"), "const t = 1;\n").unwrap();
        assert_eq!(staged_paths(root), NONE);
    }

    #[test]
    fn staged_leaves_out_a_file_with_an_unresolved_conflict() {
        let (directory, base) = repository();
        let root = directory.path();
        let ours = commit(root, "old.ts", &format!("const ours = \"{MARK}\";\n"));
        git(root, &["checkout", "-q", &base]);
        let theirs = commit(root, "old.ts", &format!("const theirs = \"{MARK}\";\n"));
        git(root, &["read-tree", "-m", "-i", &base, &theirs, &ours]);
        assert!(git(root, &["ls-files", "--unmerged"]).contains("old.ts"));
        assert_eq!(staged_paths(root), NONE);
    }

    #[test]
    fn an_unknown_revision_is_an_error() {
        let (directory, _) = repository();
        let missing = GitSource::History {
            base: None,
            head: "no-such-branch".to_owned(),
        };
        assert!(Changes::read(directory.path(), &missing).is_err());
    }

    #[test]
    fn a_directory_that_is_not_a_repository_is_an_error() {
        let directory = tempfile::tempdir().unwrap();
        assert!(Changes::read(directory.path(), &GitSource::Staged).is_err());
    }

    #[test]
    fn the_source_deserializes_from_its_tagged_json() {
        let parsed: Vec<GitSource> = serde_json::from_value(json!([
            { "type": "history", "head": "HEAD" },
            { "type": "history", "base": "origin/main", "head": "HEAD" },
            { "type": "staged" }
        ]))
        .unwrap();
        assert_eq!(
            parsed,
            [
                history(None),
                history(Some("origin/main".to_owned())),
                GitSource::Staged
            ]
        );
    }

    #[test]
    fn staged_reads_only_changed_blob_in_deep_subdirectory() {
        let (directory, _) = repository();
        let root = directory.path();
        for (relative, body) in [
            ("a/b/c/keep.ts", format!("const k = \"{MARK}\";\n")),
            ("a/b/c/edit.ts", "const e = 1;\n".to_owned()),
            ("x/y/z/untouched.ts", format!("const u = \"{MARK}\";\n")),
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
            format!("const e = 1;\nconst s = \"{MARK}\";\n"),
        )
        .unwrap();
        std::fs::write(
            root.join("foo/sub.ts"),
            format!("const sub = 1;\nconst s = \"{MARK}\";\n"),
        )
        .unwrap();
        let added = root.join("new/deep/dir/added.ts");
        std::fs::create_dir_all(added.parent().unwrap()).unwrap();
        std::fs::write(&added, format!("const n = \"{MARK}\";\n")).unwrap();
        std::fs::write(
            root.join("x/y/z/unstaged.ts"),
            format!("const unstaged = \"{MARK}\";\n"),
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

        assert_eq!(
            staged_paths(root),
            ["a/b/c/edit.ts", "foo/sub.ts", "new/deep/dir/added.ts"]
        );
    }

    #[test]
    fn a_text_lists_the_lines_it_adds_and_a_file_without_any_is_left_out() {
        let (directory, base) = repository();
        let root = directory.path();
        commit(root, "a.ts", "a\nb\nc\n");
        let head = commit(root, "a.ts", "a\nnew\nb\nc\nlast");
        commit(root, "old.ts", "");
        commit(root, "empty.ts", "");
        let changes = Changes::read(root, &history(Some(format!("{head}~1")))).unwrap();
        assert_ne!(base, head);
        assert_eq!(
            changes
                .texts(&changes.paths().into_iter().collect())
                .unwrap(),
            [ChangedText {
                path: "a.ts".to_owned(),
                text: "a\nnew\nb\nc\nlast".to_owned(),
                added: vec![(2, 2), (5, 5)],
                commit: Some(head),
            }]
        );
        assert_eq!(changes.texts(&["old.ts"].into()).unwrap(), []);
        assert_eq!(changes.texts(&["empty.ts"].into()).unwrap(), []);
        assert_eq!(changes.commits(), Some(3));
    }
}
