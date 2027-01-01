use std::collections::HashSet;

use anyhow::Result;
use h56m_git::{Addition, Changes};

use super::{Detector, Source};
use crate::finding::Finding;

impl Detector {
    fn scan_addition(&self, addition: &Addition<'_>) -> Result<Vec<Finding>> {
        let source = Source {
            path: addition.path(),
            file: addition.file(),
            commit: addition.commit(),
        };
        self.scan_blocks(&source, addition.blocks())
    }

    pub fn scan_changes(&self, changes: &Changes, paths: &HashSet<&str>) -> Result<Vec<Finding>> {
        let found = changes.each(paths, |addition| self.scan_addition(addition))?;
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

    use h56m_git::{Changes, GitSource};
    use serde_json::json;

    use crate::Detector;
    use crate::finding::{Finding, digest_of};

    const TOKEN: &str = concat!("ghp", "_4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T");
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
        let rule =
            json!({ "id": "github-pat", "regex": "ghp_[0-9a-zA-Z]{36}", "keywords": ["ghp_"] });
        Detector::new(&json!({ "rules": [rule] }), []).unwrap()
    }

    fn history(base: Option<String>) -> GitSource {
        GitSource::History {
            base,
            head: "HEAD".to_owned(),
        }
    }

    fn scanned(detector: &Detector, root: &Path, source: &GitSource) -> Vec<Finding> {
        let changes = Changes::read(root, source).unwrap();
        let paths = changes.paths().into_iter().collect();
        detector.scan_changes(&changes, &paths).unwrap()
    }

    fn history_from(root: &Path, base: String) -> Vec<Finding> {
        scanned(&detector(), root, &history(Some(base)))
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
        let found = scanned(&detector, root, &history(Some(base)));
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
    fn the_excerpt_hides_a_secret_that_another_added_block_reveals() {
        let config = json!({ "rules": [{ "id": "word", "regex": "word=([a-z]+)" }] });
        let detector = Detector::new(&config, []).unwrap();
        let (directory, _) = repository();
        let root = directory.path();
        let base = commit(root, "a.txt", "keep\n");
        commit(root, "a.txt", "word=ab\nkeep\nword=ba abab\n");
        let found = scanned(&detector, root, &history(Some(base)));
        let shown: Vec<(usize, &str)> = found
            .iter()
            .map(|finding| (finding.line, &*finding.excerpt))
            .collect();
        assert_eq!(shown, [(1, "word=**"), (3, "word=** ****")]);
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
        let added = scanned(&detector, root, &history(Some(base)));
        assert_eq!(paths(&added), NONE);
        let whole = detector.scan("pair.yml", text.as_bytes()).unwrap();
        assert_eq!(paths(&whole), ["pair.yml"]);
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
