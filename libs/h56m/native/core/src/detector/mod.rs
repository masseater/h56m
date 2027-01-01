mod changes;
mod codec;
mod config;
mod excerpt;
mod facts;
mod hits;
mod judge;
mod lossy;
mod owners;
mod rules;
mod scanner;

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context as _, Result, ensure};
use h56m_filter::Confidence;
use h56m_text::{Columns, Lines};
use rayon::prelude::*;
use serde_json::Value;
use tracing::info_span;

use crate::finding::{Finding, digest_of};
use config::Config;
use excerpt::{Excerpts, Secrets};
use hits::Hit;
use scanner::Scanner;

const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";
const DIGEST: usize = 64;
const HELD: usize = 4;

static COMPILED: Compiled = Compiled(Mutex::new(Vec::new()));

struct Compiled(Mutex<Vec<(Config, Arc<Scanner>)>>);

impl Compiled {
    fn scanner(&self, config: &Value) -> Result<Arc<Scanner>> {
        let config = Config::read(config)?;
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let known = held.iter().position(|(known, _)| *known == config);
        if let Some(known) = known {
            held[..=known].rotate_right(1);
        } else {
            let _span = info_span!("h56m.compile_rules").entered();
            let scanner = Arc::new(Scanner::new(&config)?);
            held.truncate(HELD - 1);
            held.insert(0, (config, scanner));
        }
        Ok(Arc::clone(&held[0].1))
    }
}

pub struct Detector {
    scanner: Arc<Scanner>,
    ignored: HashSet<String>,
}

struct Source<'a> {
    path: &'a str,
    file: &'a [u8],
    commit: Option<String>,
}

fn is_digest(value: &str) -> bool {
    value.len() == DIGEST
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn digests(ignored: impl IntoIterator<Item = String>) -> Result<HashSet<String>> {
    let mut digests = HashSet::new();
    for (index, value) in ignored.into_iter().enumerate() {
        ensure!(
            is_digest(&value),
            "ignoredSecrets[{index}] is not a digest, write the {DIGEST} lowercase hex digits that \
             follow sha256: in the message of the finding"
        );
        digests.insert(value);
    }
    Ok(digests)
}

fn read_file(root: &Path, path: &str) -> Result<Option<Vec<u8>>> {
    let file = root.join(path);
    if !fs::symlink_metadata(&file).is_ok_and(|found| found.is_file()) {
        return Ok(None);
    }
    let bytes = fs::read(&file).with_context(|| format!("cannot read {path}"))?;
    Ok(Some(bytes))
}

impl Detector {
    pub fn new(config: &Value, ignored: impl IntoIterator<Item = String>) -> Result<Self> {
        Ok(Self {
            scanner: COMPILED.scanner(config)?,
            ignored: digests(ignored)?,
        })
    }

    fn finding(
        &self,
        source: &Source<'_>,
        above: usize,
        columns: &mut Columns<'_>,
        excerpts: &mut Excerpts<'_>,
        hit: &Hit,
    ) -> Option<Finding> {
        let rule = self.scanner.rule(hit);
        let digest = digest_of(if rule.reads_text() {
            &hit.secret
        } else {
            source.file
        });
        if self.ignored.contains(&digest) {
            return None;
        }
        let (before_start, before_end) = columns.before(hit.start, hit.end);
        let confidence = hit.confidence.or(rule.config.confidence);
        Some(Finding {
            rule: rule.config.id.clone(),
            description: rule.config.description.clone(),
            confidence: confidence.unwrap_or(Confidence::Medium),
            path: source.path.to_owned(),
            line: hit.start_line + above,
            column: before_start + 1,
            end_line: hit.end_line + above,
            end_column: before_end,
            excerpt: excerpts.of(hit),
            digest,
            secret: String::from_utf8_lossy(&hit.secret).into_owned(),
            commit: source.commit.clone(),
            encoded: hit.encoded,
        })
    }

    pub fn scan(&self, path: &str, text: &[u8]) -> Result<Vec<Finding>> {
        let source = Source {
            path,
            file: text,
            commit: None,
        };
        self.scan_blocks(&source, [(text, 0)])
    }

    fn scan_blocks<'a>(
        &self,
        source: &Source<'_>,
        blocks: impl IntoIterator<Item = (&'a [u8], usize)>,
    ) -> Result<Vec<Finding>> {
        let span = info_span!(parent: None, "h56m.scan", "code.file.path" = source.path);
        let _entered = span.entered();
        let is_ignored =
            |secret: &[u8]| !self.ignored.is_empty() && self.ignored.contains(&digest_of(secret));
        let scanned = blocks.into_iter().filter_map(|(text, above)| {
            let text = lossy::decoded(text);
            let mut hits = self.scanner.scan(source.path, &text, &is_ignored);
            hits.sort_by_key(|hit| (hit.start, hit.end));
            (!hits.is_empty()).then_some((text, above, hits))
        });
        let scanned: Vec<_> = scanned.collect();
        let mut findings = Vec::new();
        if scanned.is_empty() {
            return Ok(findings);
        }
        let secrets = Secrets::of(scanned.iter().map(|(.., hits)| hits))?;
        for (text, above, hits) in &scanned {
            let lines = Lines::new(text);
            let mut columns = Columns::new(&lines);
            let mut excerpts = Excerpts::new(text, hits, &secrets);
            findings.extend(
                hits.iter().filter_map(|hit| {
                    self.finding(source, *above, &mut columns, &mut excerpts, hit)
                }),
            );
        }
        Ok(findings)
    }

    fn scan_each(
        &self,
        paths: &[String],
        read: impl Fn(&str) -> Result<Option<Vec<u8>>> + Sync,
    ) -> Result<Vec<Finding>> {
        let found: Vec<Result<Vec<Finding>>> = paths
            .par_iter()
            .map(|path| {
                let Some(bytes) = read(path)? else {
                    return Ok(Vec::new());
                };
                self.scan(path, bytes.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&bytes))
            })
            .collect();
        let mut findings = Vec::new();
        for found in found {
            findings.extend(found?);
        }
        Ok(findings)
    }

    pub fn scan_files(&self, root: &Path, paths: &[String]) -> Result<Vec<Finding>> {
        self.scan_each(paths, |path| read_file(root, path))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use base64::Engine as _;
    use serde_json::{Value, json};

    use super::{BYTE_ORDER_MARK, Compiled, Detector, HELD};
    use crate::finding::{Finding, digest_of};
    use h56m_filter::Confidence;

    const TOKEN: &str = concat!("ghp", "_4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T");
    const NONE: [&str; 0] = [];

    fn defaults() -> Value {
        json!({ "rules": [
            {
                "id": "github-pat",
                "description": "Uncovered a GitHub Personal Access Token",
                "regex": "ghp_[0-9a-zA-Z]{36}",
                "keywords": ["ghp_"]
            },
            {
                "id": "generic-username",
                "description": "A username next to other secrets",
                "regex": "username:\\s*\"([^\"]+)\"",
                "keywords": ["username"],
                "skipReport": true
            }
        ] })
    }

    fn extended(key: &str, value: Value) -> Value {
        let mut config = defaults();
        config[key] = value;
        config
    }

    fn detector(config: &Value) -> Detector {
        Detector::new(config, []).unwrap()
    }

    fn found(detector: &Detector, path: &str, text: &str) -> Vec<Finding> {
        detector.scan(path, text.as_bytes()).unwrap()
    }

    fn rules(detector: &Detector, text: &str) -> Vec<String> {
        found(detector, "a.ts", text)
            .into_iter()
            .map(|finding| finding.rule)
            .collect()
    }

    #[test]
    fn reports_a_rule_with_its_metadata() {
        let found = found(
            &detector(&defaults()),
            "a.ts",
            &format!("token = \"{TOKEN}\"\n"),
        );
        assert_eq!(found.len(), 1);
        let finding = &found[0];
        assert_eq!(finding.rule, "github-pat");
        assert_eq!(finding.path, "a.ts");
        assert_eq!(finding.secret, TOKEN);
        assert_eq!(finding.digest, digest_of(TOKEN.as_bytes()));
        assert_eq!(finding.confidence, Confidence::Medium);
        assert!(!finding.encoded);
        assert!(finding.description.contains("GitHub"));
    }

    #[test]
    fn positions_are_one_based_utf16_columns_with_an_inclusive_end() {
        let text = format!("a\r\nx = \"{TOKEN}\"\r\nあいう {TOKEN}\n");
        let found = found(&detector(&defaults()), "a.ts", &text);
        let positions: Vec<_> = found
            .iter()
            .map(|finding| {
                (
                    finding.line,
                    finding.column,
                    finding.end_line,
                    finding.end_column,
                )
            })
            .collect();
        assert_eq!(positions, [(2, 6, 2, 45), (3, 5, 3, 44)]);
    }

    #[test]
    fn the_excerpt_hides_every_secret_of_the_line_and_keeps_its_columns() {
        let text = format!("a\r\nあ = [\"{TOKEN}\", \"{TOKEN}\"] # end\r\n");
        let found = found(&detector(&defaults()), "a.ts", &text);
        let hidden = "*".repeat(TOKEN.len());
        let line = format!("あ = [\"{hidden}\", \"{hidden}\"] # end");
        assert_eq!(
            found.iter().map(|one| &*one.excerpt).collect::<Vec<_>>(),
            [&line, &line]
        );
        let shown: String = line
            .chars()
            .skip(found[0].column - 1)
            .take(TOKEN.len())
            .collect();
        assert_eq!(shown, hidden);
    }

    #[test]
    fn the_excerpt_hides_a_secret_that_another_line_reveals() {
        let config = json!({ "rules": [{ "id": "word", "regex": "word=([a-z]+)" }] });
        let found = found(&detector(&config), "a.ts", "word=ab abab\nword=ba x\n");
        let excerpts: Vec<_> = found.iter().map(|one| &*one.excerpt).collect();
        assert_eq!(excerpts, ["word=** ****", "word=** x"]);
    }

    #[test]
    fn the_excerpt_of_a_long_repeating_secret_is_not_slow_to_hide() {
        let config = json!({ "rules": [{ "id": "word", "regex": "x+1" }] });
        let text = format!("{}1", "x".repeat(200_000));
        let found = found(&detector(&config), "a.ts", &text);
        assert_eq!(*found[0].excerpt, *"*".repeat(text.len()));
    }

    #[test]
    fn the_excerpt_hides_the_secrets_that_are_not_reported() {
        let config = json!({ "rules": [
            { "id": "id", "regex": "id_[a-z]+", "components": [{ "id": "key" }] },
            { "id": "key", "regex": "key_[a-z]+", "skipReport": true },
            { "id": "known", "regex": "known_[a-z]+" },
        ] });
        let ignored = [digest_of(b"known_a")];
        let detector = Detector::new(&config, ignored).unwrap();
        let found = found(&detector, "a.ts", "id_a key_b known_a c\n");
        assert_eq!(found.len(), 1);
        assert_eq!(&*found[0].excerpt, "**** ***** ******* c");
    }

    #[test]
    fn the_excerpt_hides_the_first_line_of_a_secret_with_several_lines() {
        let config = json!({ "rules": [
            { "id": "block", "description": "Block", "regex": "BEGIN[a-z\\n]+END" }
        ] });
        let found = found(&detector(&config), "a.ts", "key: BEGINabc\ndef\nEND\n");
        assert_eq!(&*found[0].excerpt, "key: ********");
    }

    #[test]
    fn the_excerpt_hides_the_encoded_text() {
        let encoded = concat!(
            "a2V5OiBnaHBf",
            "NEZxOHNMbTJadDlXbjZSYjFZYzNYdjdIazVQZDBKYThRZTJU"
        );
        let found = found(&detector(&defaults()), "a.ts", &format!("x {encoded} y\n"));
        let excerpt = &found[0].excerpt;
        assert!(excerpt.starts_with("x ") && excerpt.ends_with(" y"));
        assert!(!excerpt.contains(&encoded[encoded.len() - 40..]));
    }

    #[test]
    fn a_file_found_by_its_name_shows_none_of_its_text() {
        let config = json!({ "rules": [
            { "id": "key-file", "description": "Key file", "path": "\\.p12$" }
        ] });
        let found = found(&detector(&config), "a.p12", "content\n");
        assert_eq!(&*found[0].excerpt, "");
    }

    #[test]
    fn decodes_base64_and_marks_the_finding() {
        let encoded = concat!(
            "a2V5OiBnaHBf",
            "NEZxOHNMbTJadDlXbjZSYjFZYzNYdjdIazVQZDBKYThRZTJU"
        );
        let found = found(&detector(&defaults()), "a.ts", &format!("{encoded}\n"));
        assert_eq!(found.len(), 1);
        assert!(found[0].encoded);
        assert_eq!(found[0].secret, TOKEN);
    }

    #[test]
    fn a_decode_depth_of_zero_reads_only_the_text_as_written() {
        let encoded = concat!(
            "a2V5OiBnaHBf",
            "NEZxOHNMbTJadDlXbjZSYjFZYzNYdjdIazVQZDBKYThRZTJU"
        );
        let config = extended("maxDecodeDepth", json!(0));
        assert_eq!(rules(&detector(&config), &format!("{encoded}\n")), NONE);
    }

    #[test]
    fn finds_a_secret_after_binary_bytes() {
        let mut text = vec![0, 159, 146, 150, 255, b'\n'];
        text.extend_from_slice(format!("token = \"{TOKEN}\"\n").as_bytes());
        let found = detector(&defaults()).scan("a.bin", &text).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].secret, TOKEN);
    }

    #[test]
    fn finds_nothing_in_plain_or_binary_text() {
        let detector = detector(&defaults());
        assert_eq!(rules(&detector, "const answer = 42;\n"), NONE);
        assert_eq!(rules(&detector, ""), NONE);
        assert_eq!(
            detector
                .scan("a.bin", &[0, 159, 146, 150, 255])
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn skips_secrets_whose_digest_is_ignored() {
        let ignoring = Detector::new(&defaults(), [digest_of(TOKEN.as_bytes())]).unwrap();
        assert_eq!(rules(&ignoring, &format!("token = \"{TOKEN}\"\n")), NONE);
    }

    #[test]
    fn a_marker_on_the_line_of_a_secret_drops_nothing() {
        let detector = detector(&defaults());
        for text in [
            format!("GH_TOKEN={TOKEN} # gitleaks:allow\n"),
            format!("h56m:allow を消したら {TOKEN} が見つかった\n"),
            format!("{{ \"token\": \"{TOKEN}\", \"note\": \"betterleaks:allow\" }}\n"),
        ] {
            assert_eq!(rules(&detector, &text), ["github-pat"], "{text}");
        }
    }

    #[test]
    fn the_global_filter_sees_the_line_and_the_path() {
        let filter = "matchesAny(finding.line, [`PUBLIC_FIXTURE`]) || matchesAny(attributes[\"path\"], [`^fixtures/`])";
        let config = extended("filter", json!(filter));
        let detector = detector(&config);
        assert_eq!(
            rules(&detector, &format!("PUBLIC_FIXTURE = \"{TOKEN}\"\n")),
            NONE
        );
        assert_eq!(
            found(&detector, "fixtures/a.ts", &format!("t = \"{TOKEN}\"\n")).len(),
            0
        );
        assert_eq!(
            found(&detector, "src/a.ts", &format!("t = \"{TOKEN}\"\n")).len(),
            1
        );
    }

    #[test]
    fn a_prefilter_skips_only_the_rules_that_have_it() {
        let skipped = "matchesAny(attributes[\"path\"], [`\\.lock$`])";
        let config = json!({ "rules": [
            { "id": "short", "regex": "\\b(ab_[0-9]{8})", "keywords": ["ab_"] },
            { "id": "long", "regex": "\\b(ab_[0-9]{12})\\b", "keywords": ["ab_"], "specificity": 10, "prefilter": skipped },
            { "id": "pair", "regex": "\\b(cd_[0-9]{8})\\b", "keywords": ["cd_"], "components": [{ "id": "long" }] }
        ] });
        let detector = detector(&config);
        let ids = |path: &str| -> Vec<String> {
            found(&detector, path, "ab_123456789012\ncd_12345678\n")
                .into_iter()
                .map(|finding| finding.rule)
                .collect()
        };
        assert_eq!(ids("a.ts"), ["pair"]);
        assert_eq!(ids("a.lock"), ["short"]);
    }

    #[test]
    fn a_filter_that_cannot_work_is_refused_with_its_reason() {
        let filter = |rule: &str, global: &str| {
            let config = json!({
                "filter": global,
                "rules": [{ "id": "only", "regex": "\\b(only_[0-9]{8})\\b", "filter": rule }]
            });
            Detector::new(&config, [])
                .err()
                .map(|error| format!("{error:#}"))
        };
        assert_eq!(filter("len(finding.secret) > 99", "false"), None);
        assert_eq!(
            filter("size(finding.secret) > 99", "").as_deref(),
            Some("invalid filter of only: unknown function size")
        );
        assert_eq!(
            filter("", "matchesAny(finding.secret, [`a`]").as_deref(),
            Some("invalid global filter: expected ,: unexpected the end")
        );
    }

    #[test]
    fn a_level_that_a_filter_sets_stays_even_when_the_filter_fails() {
        let detector = detector(&json!({
            "filter": "let _ = setConfidence(\"high\"); false",
            "rules": [
                {
                    "id": "raised",
                    "regex": "\\b(raised_[0-9]{8})\\b",
                    "confidence": "low",
                    "filter": "finding.confidence != \"high\""
                },
                {
                    "id": "failing",
                    "regex": "\\b(failing_[0-9]{8})\\b",
                    "confidence": "low",
                    "filter": "let _ = setConfidence(\"medium\"); 1 % len(\"\") == 0"
                }
            ]
        }));
        let found: Vec<(String, Confidence)> =
            found(&detector, "a.txt", "raised_12345678\nfailing_12345678\n")
                .into_iter()
                .map(|finding| (finding.rule, finding.confidence))
                .collect();
        assert_eq!(
            found,
            [
                ("raised".to_owned(), Confidence::High),
                ("failing".to_owned(), Confidence::Medium)
            ]
        );
    }

    #[test]
    fn a_prefilter_that_fails_skips_nothing() {
        let detector = detector(&json!({
            "rules": [{
                "id": "only",
                "regex": "\\b(only_[0-9]{8})\\b",
                "prefilter": "split(attributes.path, \"/\")[1] == \"vendor\""
            }]
        }));
        let ids = |path: &str| found(&detector, path, "only_12345678\n").len();
        assert_eq!(
            (ids("src/vendor/a.ts"), ids("src/a.ts"), ids("a.ts")),
            (0, 1, 1)
        );
    }

    #[test]
    fn the_entropy_of_a_finding_counts_letters() {
        let detector = detector(&json!({
            "rules": [{
                "id": "only",
                "regex": "key=(\\S+)",
                "filter": "finding.entropy in [\"0.5\", \"2\"]"
            }]
        }));
        assert_eq!(rules(&detector, "key=éé\n"), NONE);
        assert_eq!(rules(&detector, "key=abcd\n"), NONE);
        assert_eq!(rules(&detector, "key=ab\n"), ["only"]);
    }

    #[test]
    fn a_rule_reads_its_regex_like_go() {
        for (regex, found, missed) in [
            (r"key=(\p{Lu}{4}[0-9]{4})", "key=ÉÀAB1234", "key=éàab1234"),
            ("key=([[a-c]{4}[&&]{2})", "key=[abc&&", "key=abcd&&"),
            (r"key=(\x{e9}{4}x{,2})", "key=ééééx{,2}", "key=ééééxx"),
        ] {
            let detector = detector(&json!({ "rules": [{ "id": "only", "regex": regex }] }));
            assert_eq!(rules(&detector, found), ["only"], "{regex}");
            assert_eq!(rules(&detector, missed), NONE, "{regex}");
        }
    }

    #[test]
    fn a_rule_filter_drops_its_own_findings() {
        let config = json!({
            "rules": [{
                "id": "pasted",
                "regex": "\\b([A-Za-z0-9]{32})\\b",
                "filter": "entropy(finding[\"secret\"]) < 4.0"
            }]
        });
        let detector = detector(&config);
        assert_eq!(rules(&detector, "aaaaaaaaaaaaaaaabbbbbbbbbbbbbbbb\n"), NONE);
        assert_eq!(
            rules(&detector, "Zq3x9LmT7vR2nB8kW4yH6pD1sF5gJ0cA\n"),
            ["pasted"]
        );
    }

    #[test]
    fn helper_rules_are_not_reported_on_their_own() {
        let detector = detector(&defaults());
        let found = rules(&detector, "username: \"deploy-bot\"\n");
        assert!(
            !found.iter().any(|rule| rule == "generic-username"),
            "{found:?}"
        );
    }

    #[test]
    fn compiles_each_config_once() {
        let compiled = Compiled(Mutex::default());
        let other = extended("maxDecodeDepth", json!(0));
        let first = compiled.scanner(&defaults()).unwrap();
        let again = compiled.scanner(&defaults()).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        assert!(!Arc::ptr_eq(&first, &compiled.scanner(&other).unwrap()));
    }

    #[test]
    fn holds_only_the_configs_it_used_last() {
        let compiled = Compiled(Mutex::default());
        let config = |id: usize| json!({ "rules": [{ "id": id.to_string(), "regex": "a" }] });
        let first = compiled.scanner(&config(0)).unwrap();
        let second = Arc::downgrade(&compiled.scanner(&config(1)).unwrap());
        for id in 2..=HELD {
            compiled.scanner(&config(id)).unwrap();
            let again = compiled.scanner(&config(0)).unwrap();
            assert!(Arc::ptr_eq(&first, &again));
        }
        assert_eq!(compiled.0.lock().unwrap().len(), HELD);
        assert!(second.upgrade().is_none());
    }

    #[test]
    fn scans_what_it_reads_in_the_order_of_the_paths() {
        let detector = detector(&json!({ "rules": [{ "id": "a", "regex": "key" }] }));
        let paths = ["b", "missing", "a"].map(str::to_owned);
        let read = |path: &str| {
            Ok((path != "missing").then(|| [BYTE_ORDER_MARK, b"key ", path.as_bytes()].concat()))
        };
        let found = detector.scan_each(&paths, read).unwrap();
        let places = found.iter().map(|found| (&*found.path, found.column));
        assert_eq!(places.collect::<Vec<_>>(), [("b", 1), ("a", 1)]);
        let failing = |path: &str| match path {
            "b" => Ok(None),
            _ => anyhow::bail!("cannot read {path}"),
        };
        let error = detector.scan_each(&paths, failing).unwrap_err();
        assert_eq!(error.to_string(), "cannot read missing");
    }

    #[test]
    fn many_secrets_are_found_without_comparing_every_two() {
        let rule = |id: &str, regex: &str, specificity: usize| json!({ "id": id, "regex": regex, "specificity": specificity });
        let config =
            json!({ "rules": [rule("low", "ab[0-9]{6}", 1), rule("high", "[a-z]b[0-9]{6}", 2)] });
        let detector = detector(&config);
        let words: Vec<String> = (0..40_000).map(|at| format!("ab{at:06}")).collect();
        let text = words.join(" ");
        let encoded = base64::engine::general_purpose::STANDARD.encode(&text);
        for text in [text.replace(' ', "\n"), text, encoded] {
            let rules = rules(&detector, &text);
            assert_eq!(rules.len(), 40_000);
            assert!(rules.iter().all(|rule| rule == "high"));
        }
    }

    #[test]
    fn rejects_an_invalid_config() {
        let bad_regex = json!({ "rules": [{ "id": "bad", "regex": "(" }] });
        assert!(Detector::new(&bad_regex, []).is_err());
        let unknown = extended("unknownKey", json!(true));
        assert!(Detector::new(&unknown, []).is_err());
        let level = json!({ "rules": [{ "id": "a", "regex": "a", "confidence": "hihg" }] });
        assert!(Detector::new(&level, []).is_err());
    }

    #[test]
    fn orders_findings_by_position() {
        let config =
            json!({ "rules": [{ "id": "one", "regex": "one" }, { "id": "two", "regex": "two" }] });
        assert_eq!(rules(&detector(&config), "two one\n"), ["two", "one"]);
    }

    #[test]
    fn a_rule_with_components_needs_them_nearby() {
        let config = json!({ "rules": [
            { "id": "pair", "regex": "\\bid_([a-z0-9]{8})\\b", "keywords": ["id_"], "components": [{ "id": "key", "within": "2L" }] },
            { "id": "key", "regex": "\\bkey_([a-z0-9]{8})\\b", "keywords": ["key_"], "skipReport": true }
        ] });
        let detector = detector(&config);
        assert_eq!(rules(&detector, "id_abcd1234\nkey_wxyz9876\n"), ["pair"]);
        assert_eq!(rules(&detector, "id_abcd1234\n\n\n\nkey_wxyz9876\n"), NONE);
    }

    #[test]
    fn a_component_found_only_in_a_deeper_encoding_stays_hidden() {
        let config = json!({ "rules": [
            { "id": "pair", "regex": "pair", "components": [{ "id": "near", "within": "80C" }] },
            { "id": "near", "regex": "near[0-9]{12}" }
        ] });
        let encode = |text: &str| base64::engine::general_purpose::STANDARD.encode(text);
        let (once, twice) = (
            encode("near123456789012"),
            encode(&encode("near123456789012")),
        );
        let gap = " ".repeat(100);
        let text = format!("pair {once} {twice}{gap}pair near123456789012 {twice}");
        assert_eq!(rules(&detector(&config), &text), ["pair", "pair"]);
    }

    #[test]
    fn a_component_that_decoding_removes_keeps_its_place() {
        let encoded = base64::engine::general_purpose::STANDARD.encode("near123456789012");
        let config = json!({ "rules": [
            {
                "id": "pair", "regex": "pair", "specificity": 2, "components": [
                    { "id": "near", "within": "80C" },
                    { "id": "written", "within": "80C", "optional": true }
                ]
            },
            { "id": "near", "regex": "near[0-9]{12}|side", "specificity": 1, "skipReport": true },
            { "id": "written", "regex": "bmVh[0-9A-Za-z]+", "specificity": 1 },
            { "id": "generic", "regex": "[0-9A-Za-z]{20,}" }
        ] });
        let detector = detector(&config);
        let text = format!("pair side {encoded}");
        assert_eq!(rules(&detector, &text), ["pair"]);
    }

    #[test]
    fn a_distance_of_the_largest_number_reaches_the_whole_text() {
        for within in ["18446744073709551615C", "18446744073709551615L"] {
            let config = json!({ "rules": [
                { "id": "a", "regex": "aa", "components": [{ "id": "b", "within": within }] },
                { "id": "b", "regex": "bb" }
            ] });
            for text in ["aa bb", "bb aa", "\naa\nbb", "\nbb\naa"] {
                assert_eq!(rules(&detector(&config), text), ["a"], "{within} {text:?}");
            }
        }
    }

    #[test]
    fn a_more_specific_rule_hides_a_generic_one_on_the_same_secret() {
        let config = json!({ "rules": [
            { "id": "generic", "regex": "token = \"([a-zA-Z0-9_]{20,})\"", "keywords": ["token"] },
            { "id": "specific", "regex": "ghp_[0-9a-zA-Z]{36}", "keywords": ["ghp_"], "specificity": 10 }
        ] });
        assert_eq!(
            rules(&detector(&config), &format!("token = \"{TOKEN}\"\n")),
            ["specific"]
        );
    }

    #[test]
    fn a_rule_is_not_hidden_by_its_own_more_specific_component() {
        let config = json!({ "rules": [
            { "id": "db-password", "regex": "://[a-z]+:([^@]+)@", "components": [{ "id": "db-url" }] },
            { "id": "db-url", "regex": "postgres://\\S+", "specificity": 1, "skipReport": true },
            { "id": "word", "regex": "hunter[0-9]" }
        ] });
        let text = "url = postgres://app:hunter2hunter2@db.example/main";
        assert_eq!(rules(&detector(&config), text), ["db-password"]);
    }

    #[test]
    fn an_ignored_secret_does_not_hide_the_components_near_it() {
        let config = json!({ "rules": [
            { "id": "pair", "regex": "id_[a-z]+", "components": [{ "id": "key" }] },
            { "id": "key", "regex": "key_[a-z]+" }
        ] });
        let found = |ignored: &[&str]| -> Vec<(String, String)> {
            let ignored = ignored.iter().map(|secret| digest_of(secret.as_bytes()));
            let detector = Detector::new(&config, ignored).unwrap();
            let found = found(&detector, "a.ts", "id_a key_b");
            let found = found.into_iter();
            found
                .map(|one| (one.rule, one.excerpt.to_string()))
                .collect()
        };
        let one = |rule: &str| vec![(rule.to_owned(), "**** *****".to_owned())];
        assert_eq!(found(&[]), one("pair"));
        assert_eq!(found(&["id_a"]), one("key"));
        assert_eq!(found(&["key_b"]), []);
        assert_eq!(found(&["id_a", "key_b"]), []);
    }

    #[test]
    fn an_ignored_secret_does_not_hide_a_weaker_one_in_it() {
        let config = json!({ "rules": [
            { "id": "url", "regex": "postgres://\\S+", "specificity": 1 },
            { "id": "password", "regex": "://[a-z]+:([^@]+)@" }
        ] });
        let url = "postgres://app:hunter2hunter2@db.example/main";
        let text = format!("u = {url}");
        assert_eq!(rules(&detector(&config), &text), ["url"]);
        let ignoring = Detector::new(&config, [digest_of(url.as_bytes())]).unwrap();
        assert_eq!(rules(&ignoring, &text), ["password"]);
    }

    #[test]
    fn a_path_rule_reports_the_file_itself() {
        let config = json!({ "rules": [{ "id": "keystore", "path": "\\.p12$" }] });
        let detector = detector(&config);
        assert_eq!(found(&detector, "certs/a.p12", "x").len(), 1);
        assert_eq!(found(&detector, "certs/a.pem", "x").len(), 0);
    }

    #[test]
    fn a_file_found_by_its_name_has_the_digest_of_its_content() {
        let config = json!({ "rules": [{ "id": "keystore", "path": "\\.p12$" }] });
        let known = digest_of(b"development");
        let ignoring = Detector::new(&config, [known.clone()]).unwrap();
        let digests = |detector: &Detector, text: &str| -> Vec<String> {
            found(detector, "a.p12", text)
                .into_iter()
                .map(|finding| finding.digest)
                .collect()
        };
        assert_eq!(digests(&detector(&config), "development"), [known]);
        assert_eq!(digests(&ignoring, "development"), NONE);
        assert_eq!(digests(&ignoring, "production"), [digest_of(b"production")]);
    }

    #[test]
    fn decodes_hex_and_percent_text() {
        let hex: String = format!("key: {TOKEN}")
            .bytes()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .concat();
        let percent: String = TOKEN
            .bytes()
            .map(|b| format!("%{b:02X}"))
            .collect::<Vec<_>>()
            .concat();
        let detector = detector(&defaults());
        for text in [format!("v = {hex}\n"), format!("v = {percent}\n")] {
            let found = found(&detector, "a.ts", &text);
            assert_eq!(found.len(), 1, "{text}");
            assert!(found[0].encoded);
            assert_eq!(found[0].secret, TOKEN);
        }
    }

    #[test]
    fn keeps_its_place_after_invalid_utf8() {
        let mut text = vec![0xff, 0xfe, b'\n'];
        text.extend_from_slice(format!("t = \"{TOKEN}\"\n").as_bytes());
        let found = detector(&defaults()).scan("a.ts", &text).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].secret, TOKEN);
        assert_eq!((found[0].line, found[0].column), (2, 6));
    }

    #[test]
    fn an_ignored_secret_is_a_digest() {
        let config = json!({ "rules": [{ "id": "a", "regex": "a" }] });
        let digest = "87eade6498cc0be3207bf8dbb25e298cf66c568e42fc08e699c36d32faf58791";
        assert!(Detector::new(&config, [digest.to_owned()]).is_ok());
        for wrong in [
            format!("sha256:{digest}"),
            digest.to_uppercase(),
            digest[..12].to_owned(),
            "hunter-2".to_owned(),
            String::new(),
        ] {
            let ignored = [digest.to_owned(), wrong.clone()];
            let refusal = Detector::new(&config, ignored).err().unwrap().to_string();
            assert_eq!(
                refusal,
                "ignoredSecrets[1] is not a digest, write the 64 lowercase hex digits that follow \
                 sha256: in the message of the finding",
                "{wrong}"
            );
        }
    }

    #[test]
    fn rejects_duplicate_ids_and_unknown_components() {
        let duplicate =
            json!({ "rules": [{ "id": "a", "regex": "a" }, { "id": "a", "regex": "b" }] });
        assert!(Detector::new(&duplicate, []).is_err());
        let dangling =
            json!({ "rules": [{ "id": "a", "regex": "a", "components": [{ "id": "b" }] }] });
        assert!(Detector::new(&dangling, []).is_err());
    }

    #[test]
    fn refuses_a_component_that_is_more_than_a_text_to_find() {
        for (component, expected) in [
            (
                json!({ "id": "b", "path": "\\.key$" }),
                "a: component \"b\" has no regex, write its path as the path of a",
            ),
            (
                json!({ "id": "b", "regex": "b", "components": [{ "id": "c" }] }),
                "a: component \"b\" has components of its own, write them as components of a",
            ),
        ] {
            let config = json!({ "rules": [
                { "id": "a", "regex": "a", "components": [{ "id": "b" }] },
                component,
                { "id": "c", "regex": "c" }
            ] });
            let refusal = Detector::new(&config, []).err().unwrap();
            assert_eq!(refusal.to_string(), expected);
        }
    }

    fn refusal(rule: &Value) -> Option<String> {
        let key = json!({ "id": "key", "regex": "\\bkey_[a-z0-9]{8}\\b", "skipReport": true });
        Detector::new(&json!({ "rules": [rule, key] }), [])
            .err()
            .map(|error| format!("{error:#}"))
    }

    #[test]
    fn a_distance_it_cannot_read_is_refused() {
        let pair = |within: &str| json!({ "id": "pair", "regex": "\\bid_[a-z0-9]{8}\\b", "components": [{ "id": "key", "within": within }] });
        for within in ["", "1L", "20L", "7L,200C", "-2L", "+10C", "-2L,+5L"] {
            assert_eq!(refusal(&pair(within)), None, "{within}");
        }
        for within in [
            "5 lines",
            "abc",
            "5 L",
            "\u{ff15}L",
            "5",
            "0",
            "5l",
            "L",
            "-L",
            "++5L",
            "5L,",
            "-2L, +5L",
            " 5L",
            "99999999999999999999L",
        ] {
            assert_eq!(
                refusal(&pair(within)),
                Some(format!(
                    "pair: within {within:?} is not a distance, write digits and L for lines or C \
                     for bytes such as 5L or 200C, with - first for before the match or + for \
                     after it such as -2L,+10L"
                ))
            );
        }
    }

    #[test]
    fn a_value_group_that_the_regex_does_not_have_is_refused() {
        for (regex, group, refused) in [
            ("(acme)_live", 0, None),
            ("(acme)_live", 1, None),
            ("(acme)_live", 3, Some(1)),
            ("(acme)_(?:live)_(?P<value>[a-z]{4})", 2, None),
            ("(acme)_(?:live)_(?P<value>[a-z]{4})", 3, Some(2)),
            ("acme_live", 1, Some(0)),
        ] {
            assert_eq!(
                refusal(&json!({ "id": "acme", "regex": regex, "valueGroup": group })),
                refused.map(|groups| format!(
                    "acme: valueGroup {group} is not a capture group of the regex, write a number \
                     up to {groups}"
                )),
                "{regex}"
            );
        }
        assert_eq!(
            refusal(&json!({ "id": "acme", "path": "(acme)", "valueGroup": 1 })).as_deref(),
            Some("acme: valueGroup 1 is not a capture group of the regex, write a number up to 0")
        );
    }

    #[test]
    fn a_filter_reads_named_captures_and_entropy() {
        let config = json!({ "rules": [{
            "id": "named",
            "regex": "(?P<kind>live|test)_(?P<value>[a-z0-9]{12})",
            "keywords": ["live_", "test_"],
            "filter": "finding[\"captures\"][\"kind\"] == \"test\" || finding[\"entropy\"] == \"0\""
        }] });
        let detector = detector(&config);
        assert_eq!(rules(&detector, "live_a1b2c3d4e5f6\n"), ["named"]);
        assert_eq!(rules(&detector, "test_a1b2c3d4e5f6\n"), NONE);
    }
}
