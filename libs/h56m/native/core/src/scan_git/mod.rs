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
use serde::{Deserialize, Serialize};
use tracing::info_span;

use crate::detector::{Detector, Part};
use crate::finding::Finding;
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
    let index = repository.open_index()?;
    let entries = index
        .entries()
        .iter()
        .filter(|entry| {
            entry.stage() == Stage::Unconflicted
                && matches!(entry.mode, Mode::FILE | Mode::FILE_EXECUTABLE)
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

    fn each<T: Send>(
        &self,
        paths: &HashSet<&str>,
        read: impl Fn(&Change, &Added) -> Result<T> + Sync,
    ) -> Result<Vec<T>> {
        let mut found = caught(|| {
            self.reading_order(paths)
                .par_iter()
                .with_min_len(LEAST_PER_JOB)
                .map_init(
                    || Contents::new(self.repository.to_thread_local()),
                    |contents, (at, change)| {
                        let Version { blob, parents, .. } = &change.version;
                        Ok((*at, read(change, &contents.added(*blob, parents)?)?))
                    },
                )
                .collect::<Result<Vec<_>>>()
        })?;
        found.sort_unstable_by_key(|(at, _)| *at);
        Ok(found.into_iter().map(|(_, read)| read).collect())
    }

    pub fn texts(&self, paths: &HashSet<&str>) -> Result<Vec<ChangedText>> {
        let _span = info_span!("h56m.changed_texts", "h56m.files" = paths.len()).entered();
        let mut texts = self.each(paths, |change, added| {
            Ok(ChangedText {
                path: change.version.path.clone(),
                text: added.text.to_str_lossy().into_owned(),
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
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::process::Command;

    use anyhow::Result;
    use serde_json::json;

    use super::{Changes, GitSource, Message};
    use crate::detector::Detector;
    use crate::finding::{Finding, digest_of};

    const TOKEN: &str = concat!("ghp", "_4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T");
    const PRESET: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/preset.toml");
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
        std::fs::write(root.join("old.ts"), format!("const t = \"{TOKEN}\";\n")).unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "old"]);
        let base = git(root, &["rev-parse", "HEAD"]);
        (directory, base)
    }

    fn detector() -> Detector {
        Detector::new(&json!({ "extend": { "path": PRESET } }), []).unwrap()
    }

    fn history(base: Option<String>) -> GitSource {
        GitSource::History {
            base,
            head: "HEAD".to_owned(),
        }
    }

    fn scanned(detector: &Detector, root: &Path, source: &GitSource) -> Result<Vec<Finding>> {
        let changes = Changes::read(root, source)?;
        detector.scan_changes(&changes, &changes.paths().into_iter().collect())
    }

    fn history_from(root: &Path, base: String) -> Vec<Finding> {
        scanned(&detector(), root, &history(Some(base))).unwrap()
    }

    fn staged_paths(root: &Path) -> Vec<String> {
        let found = scanned(&detector(), root, &GitSource::Staged).unwrap();
        found.into_iter().map(|finding| finding.path).collect()
    }

    #[test]
    fn history_covers_only_commits_after_the_base() {
        let (directory, base) = repository();
        let root = directory.path();
        let head = commit(root, "new.ts", &format!("const u = \"{TOKEN}\";\n"));
        let found = history_from(root, base);
        assert_eq!(paths(&found), ["new.ts"]);
        assert_eq!(found[0].commit.as_deref(), Some(head.as_str()));
    }

    #[test]
    fn staged_reads_the_index() {
        let (directory, _) = repository();
        let root = directory.path();
        std::fs::write(root.join("staged.ts"), format!("const s = \"{TOKEN}\";\n")).unwrap();
        git(root, &["add", "staged.ts"]);
        assert_eq!(staged_paths(root), ["staged.ts"]);
    }

    fn commit(root: &Path, name: &str, text: &str) -> String {
        std::fs::write(root.join(name), text).unwrap();
        git(root, &["add", name]);
        git(root, &["commit", "-q", "-m", name]);
        git(root, &["rev-parse", "HEAD"])
    }

    fn paths(found: &[Finding]) -> Vec<&str> {
        found.iter().map(|finding| finding.path.as_str()).collect()
    }

    #[test]
    fn history_without_a_base_covers_every_commit() {
        let (directory, _) = repository();
        let root = directory.path();
        commit(root, "new.ts", &format!("const u = \"{TOKEN}\";\n"));
        let found = scanned(&detector(), root, &history(None)).unwrap();
        assert_eq!(paths(&found), ["new.ts", "old.ts"]);
    }

    #[test]
    fn a_secret_kept_across_commits_is_reported_once_per_file() {
        let (directory, base) = repository();
        let root = directory.path();
        commit(root, "a.ts", &format!("const a = \"{TOKEN}\";\n"));
        commit(root, "a.ts", &format!("// moved\nconst a = \"{TOKEN}\";\n"));
        assert_eq!(paths(&history_from(root, base)), ["a.ts"]);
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
        let detector = Detector::new(&keys, []).unwrap();
        let found = scanned(&detector, root, &history(Some(base))).unwrap();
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
    fn a_removed_secret_still_shows_in_history() {
        let (directory, base) = repository();
        let root = directory.path();
        let added = commit(root, "a.ts", &format!("const a = \"{TOKEN}\";\n"));
        commit(root, "a.ts", "const a = process.env.TOKEN;\n");
        let found = history_from(root, base);
        assert_eq!(paths(&found), ["a.ts"]);
        assert_eq!(found[0].commit.as_deref(), Some(added.as_str()));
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
        let text = "key:\n\"bbbbbbbbbbbb\"\n";
        commit(root, "pair.yml", text);
        let added = scanned(&detector, root, &history(Some(base))).unwrap();
        assert_eq!(paths(&added), NONE);
        let whole = detector.scan("pair.yml", text.as_bytes()).unwrap();
        assert_eq!(paths(&whole), ["pair.yml"]);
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
        assert_eq!(staged_paths(root), NONE);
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
        let secret = commit(root, "a.ts", &format!("const a = \"{TOKEN}\";\n"));
        let head = commit(root, "b.ts", "const b = 1;\n");
        git(root, &["replace", &base, &head]);
        let changes = Changes::read(root, &history(None)).unwrap();
        let messages = changes.messages().unwrap();
        let listed: Vec<&str> = messages.iter().map(|one| one.commit.as_str()).collect();
        assert_eq!(listed, [&base, &secret, &head]);
    }

    #[test]
    fn a_shallow_clone_scans_only_commits_whose_parents_it_has() {
        let (origin, _) = repository();
        commit(origin.path(), "a.ts", &format!("const a = \"{TOKEN}\";\n"));
        commit(origin.path(), "b.ts", &format!("const b = \"{TOKEN}\";\n"));
        let clone = cloned(origin.path(), "--depth=2");
        let root = clone.path();
        assert_eq!(paths(&history_from(root, "HEAD~1".to_owned())), ["b.ts"]);
        let refusal = scanned(&detector(), root, &history(None)).unwrap_err();
        assert!(
            refusal.to_string().contains("git fetch --unshallow"),
            "{refusal}"
        );
        git(root, &["fetch", "-q", "--unshallow"]);
        let found = scanned(&detector(), root, &history(None)).unwrap();
        assert_eq!(paths(&found), ["a.ts", "b.ts", "old.ts"]);
    }

    #[test]
    fn a_partial_clone_says_when_it_cannot_fetch() {
        let (origin, _) = repository();
        git(origin.path(), &["config", "uploadpack.allowFilter", "true"]);
        commit(origin.path(), "old.ts", "const t = 1;\n");
        let clone = cloned(origin.path(), "--filter=blob:none");
        drop(origin);
        let refusal = scanned(&detector(), clone.path(), &history(None)).unwrap_err();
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

        assert_eq!(
            staged_paths(root),
            ["a/b/c/edit.ts", "foo/sub.ts", "new/deep/dir/added.ts"]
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

        let keys = || -> Vec<(String, usize, usize, String)> {
            scanned(&detector, root, &history(None))
                .unwrap()
                .into_iter()
                .map(|finding| (finding.path, finding.line, finding.column, finding.rule))
                .collect()
        };
        let baseline = keys();
        assert_eq!(baseline.len(), 16 * 2 * 2);
        let mut sorted = baseline.clone();
        sorted.sort();
        assert_eq!(baseline, sorted);
        for _ in 0..5 {
            assert_eq!(keys(), baseline);
        }
    }
}
