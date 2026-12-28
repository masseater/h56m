mod codec;
mod config;
mod excerpt;
mod keywords;
mod literals;
mod plan;
mod scanner;

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use anyhow::{Context as _, Result, ensure};
use rayon::prelude::*;
use serde_json::Value;
use tracing::{Span, info_span};

use crate::finding::{Confidence, Finding, digest_of};
use scanner::{Hit, Scanner};

const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";
const DIGEST: usize = 64;

static COMPILED: LazyLock<Mutex<HashMap<String, Arc<Scanner>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn compile(config: &Value) -> Result<Arc<Scanner>> {
    let key = config.to_string();
    let mut compiled = COMPILED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(scanner) = compiled.get(&key) {
        return Ok(Arc::clone(scanner));
    }
    let _span = info_span!("h56m.compile_rules").entered();
    let scanner = Arc::new(Scanner::new(config::load(config)?)?);
    compiled.insert(key, Arc::clone(&scanner));
    Ok(scanner)
}

pub struct Detector {
    scanner: Arc<Scanner>,
    ignored: HashSet<String>,
}

#[derive(Clone, Copy)]
pub struct Part<'a> {
    pub path: &'a str,
    pub text: &'a [u8],
    pub file: &'a [u8],
}

fn utf16_column(text: &[u8], offset: usize) -> usize {
    let offset = offset.min(text.len());
    let start = scanner::line_start(text, offset);
    String::from_utf8_lossy(&text[start..offset])
        .encode_utf16()
        .count()
}

struct Decoded<'a> {
    bytes: &'a [u8],
    text: Cow<'a, str>,
    original: OnceCell<Vec<(usize, usize)>>,
}

impl Decoded<'_> {
    fn new(bytes: &[u8]) -> Decoded<'_> {
        Decoded {
            bytes,
            text: String::from_utf8_lossy(bytes),
            original: OnceCell::new(),
        }
    }

    fn origins(&self) -> Vec<(usize, usize)> {
        let mut origins = Vec::new();
        let (mut text, mut at) = (0, 0);
        for chunk in self.bytes.utf8_chunks() {
            origins.push((text, at));
            text += chunk.valid().len();
            at += chunk.valid().len();
            if !chunk.invalid().is_empty() {
                origins.push((text, at));
                text += char::REPLACEMENT_CHARACTER.len_utf8();
                at += chunk.invalid().len();
            }
        }
        origins
    }

    fn offset(&self, offset: usize) -> usize {
        if matches!(self.text, Cow::Borrowed(_)) {
            return offset;
        }
        let original = self.original.get_or_init(|| self.origins());
        let index = original.partition_point(|(text, _)| *text <= offset);
        let (text, bytes) = original[index.saturating_sub(1)];
        bytes + (offset - text)
    }
}

fn confidence_of(level: &str) -> Confidence {
    match level {
        "high" => Confidence::High,
        "low" => Confidence::Low,
        _ => Confidence::Medium,
    }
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

impl Detector {
    pub fn new(config: &Value, ignored: impl IntoIterator<Item = String>) -> Result<Self> {
        Ok(Self {
            scanner: compile(config)?,
            ignored: digests(ignored)?,
        })
    }

    fn finding(&self, part: Part<'_>, decoded: &Decoded<'_>, hit: Hit) -> Finding {
        let Part { path, text, file } = part;
        let start = decoded.offset(hit.start);
        let end = decoded.offset(hit.end);
        let found = if self.scanner.names_file(&hit) {
            file
        } else {
            hit.secret.as_bytes()
        };
        Finding {
            rule: self.scanner.id(&hit).to_owned(),
            description: self.scanner.description(&hit).to_owned(),
            confidence: confidence_of(self.scanner.confidence(&hit)),
            path: path.to_owned(),
            line: hit.start_line,
            column: utf16_column(text, start) + 1,
            end_line: hit.end_line,
            end_column: utf16_column(text, end),
            start_offset: start,
            end_offset: end,
            excerpt: String::new(),
            digest: digest_of(found),
            secret: hit.secret,
            commit: None,
            encoded: hit.encoded,
        }
    }

    pub fn scan(&self, path: &str, text: &[u8]) -> Result<Vec<Finding>> {
        self.scan_part(Part {
            path,
            text,
            file: text,
        })
    }

    pub fn scan_part(&self, part: Part<'_>) -> Result<Vec<Finding>> {
        let Part { path, text, .. } = part;
        let decoded = Decoded::new(text);
        let mut findings: Vec<Finding> = self
            .scanner
            .scan(path, &decoded.text)?
            .into_iter()
            .map(|hit| self.finding(part, &decoded, hit))
            .filter(|finding| !self.ignored.contains(&finding.digest))
            .collect();
        findings.sort_by_key(|finding| (finding.start_offset, finding.end_offset));
        excerpt::write_excerpts(text, &mut findings);
        Ok(findings)
    }

    pub fn scan_files(&self, root: &Path, paths: &[String]) -> Result<Vec<Finding>> {
        let span = Span::current();
        let found: Vec<Result<Vec<Finding>>> = paths
            .par_iter()
            .map(|path| {
                let _entered =
                    info_span!(parent: &span, "h56m.scan", "code.file.path" = path.as_str())
                        .entered();
                let file = root.join(path);
                if !fs::symlink_metadata(&file).is_ok_and(|found| found.is_file()) {
                    return Ok(Vec::new());
                }
                let bytes = fs::read(&file).with_context(|| format!("cannot read {path}"))?;
                self.scan(path, bytes.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&bytes))
            })
            .collect();
        let mut findings = Vec::new();
        for found in found {
            findings.extend(found?);
        }
        Ok(findings)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use std::sync::Arc;

    use super::{Detector, compile};
    use crate::finding::{Confidence, Finding, digest_of};

    const TOKEN: &str = concat!("ghp", "_4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T");
    const PRESET: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/preset.toml");
    const NONE: [&str; 0] = [];

    fn defaults() -> Value {
        json!({ "extend": { "path": PRESET } })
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
    fn reports_a_preset_rule_with_its_metadata() {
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
            found.iter().map(|one| &one.excerpt).collect::<Vec<_>>(),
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
    fn the_excerpt_hides_the_first_line_of_a_secret_with_several_lines() {
        let config = json!({ "rules": [
            { "id": "block", "description": "Block", "regex": "BEGIN[a-z\\n]+END" }
        ] });
        let found = found(&detector(&config), "a.ts", "key: BEGINabc\ndef\nEND\n");
        assert_eq!(found[0].excerpt, "key: ********");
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
        assert_eq!(found[0].excerpt, "");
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
        let config = json!({ "extend": { "path": PRESET }, "maxDecodeDepth": 0 });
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
    fn adds_configured_rules_next_to_the_defaults() {
        let config = json!({
            "extend": { "path": PRESET },
            "rules": [{ "id": "watashi-token", "regex": "\\b(wt_[A-Za-z0-9]{20})\\b", "keywords": ["wt_"] }]
        });
        let text = format!("x = wt_abcdefghij0123456789\ny = \"{TOKEN}\"\n");
        assert_eq!(
            rules(&detector(&config), &text),
            ["watashi-token", "github-pat"]
        );
    }

    #[test]
    fn uses_only_configured_rules_without_the_defaults() {
        let config = json!({ "rules": [{ "id": "only", "regex": "\\b(only_[0-9]{8})\\b", "keywords": ["only_"] }] });
        let text = format!("only_12345678 \"{TOKEN}\"\n");
        assert_eq!(rules(&detector(&config), &text), ["only"]);
    }

    #[test]
    fn disabled_rules_stop_reporting() {
        let config = json!({ "extend": { "path": PRESET, "disabledRules": ["github-pat"] } });
        assert_eq!(
            rules(&detector(&config), &format!("t = \"{TOKEN}\"\n")),
            NONE
        );
    }

    #[test]
    fn the_global_filter_sees_the_line_and_the_path() {
        let config = json!({
            "extend": { "path": PRESET },
            "filter": "matchesAny(finding.line, [`PUBLIC_FIXTURE`]) || matchesAny(attributes[\"path\"], [`^fixtures/`])"
        });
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
            "prefilter": "split(attributes.path, \"/\")[1] == \"vendor\"",
            "rules": [{ "id": "only", "regex": "\\b(only_[0-9]{8})\\b" }]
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
        let config = defaults();
        let other = json!({ "extend": { "path": PRESET, "disabledRules": ["github-pat"] } });
        let first = compile(&config).unwrap();
        assert!(Arc::ptr_eq(&first, &compile(&config).unwrap()));
        assert!(!Arc::ptr_eq(&first, &compile(&other).unwrap()));
    }

    #[test]
    fn has_no_rules_of_its_own() {
        let built_in = json!({ "extend": { "useDefault": true } });
        assert!(Detector::new(&built_in, []).is_err());
        let custom = json!({ "rules": [{ "id": "only", "regex": "\\b(only_[0-9]{8})\\b" }] });
        assert_eq!(
            rules(&detector(&custom), &format!("t = \"{TOKEN}\"\n")),
            NONE
        );
    }

    #[test]
    fn rejects_an_invalid_config() {
        let bad_regex = json!({ "rules": [{ "id": "bad", "regex": "(" }] });
        assert!(Detector::new(&bad_regex, []).is_err());
        let unknown = json!({ "extend": { "path": PRESET }, "unknownKey": true });
        assert!(Detector::new(&unknown, []).is_err());
    }

    #[test]
    fn orders_findings_by_position() {
        let config = json!({
            "extend": { "path": PRESET },
            "rules": [{ "id": "watashi-token", "regex": "\\b(wt_[A-Za-z0-9]{20})\\b", "keywords": ["wt_"] }]
        });
        let text = format!("{TOKEN}\nwt_abcdefghij0123456789\n");
        assert_eq!(
            rules(&detector(&config), &text),
            ["github-pat", "watashi-token"]
        );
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
    fn keeps_byte_offsets_after_invalid_utf8() {
        let mut text = vec![0xff, 0xfe, b'\n'];
        text.extend_from_slice(format!("t = \"{TOKEN}\"\n").as_bytes());
        let found = detector(&defaults()).scan("a.ts", &text).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            &text[found[0].start_offset..found[0].end_offset],
            TOKEN.as_bytes()
        );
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
