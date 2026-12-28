use std::fmt::Display;
use std::path::Path;

use h56m_core::{Changes, Confidence, Detector, GitSource};
use napi::bindgen_prelude::Result;
use napi_derive::napi;
use serde_json::Value;
use tracing::info_span;

vpa_lintframe::telemetry!();

fn failed(error: impl Display) -> napi::Error {
    napi::Error::from_reason(format!("{error:#}"))
}

fn number(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

fn each<T: Into<U>, U, E: Display>(all: std::result::Result<Vec<T>, E>) -> Result<Vec<U>> {
    Ok(all.map_err(failed)?.into_iter().map(Into::into).collect())
}

#[napi(object)]
pub struct DetectorInput {
    pub config: Value,
    pub ignored: Vec<String>,
}

#[napi(object)]
pub struct TextInput {
    pub path: String,
    pub text: String,
}

#[napi(object)]
pub struct FilesInput {
    pub root: String,
    pub paths: Vec<String>,
}

#[napi(object)]
pub struct GitInput {
    pub root: String,
    pub source: Value,
}

#[napi(object)]
pub struct PathsInput {
    pub paths: Vec<String>,
}

#[napi(object, object_from_js = false)]
pub struct Finding {
    pub column: u32,
    pub commit: Option<String>,
    pub confidence: &'static str,
    pub description: String,
    pub digest: String,
    pub encoded: bool,
    pub end_column: u32,
    pub end_line: u32,
    pub line: u32,
    pub path: String,
    pub rule: String,
    pub secret: String,
}

impl From<h56m_core::Finding> for Finding {
    fn from(found: h56m_core::Finding) -> Self {
        Self {
            column: number(found.column),
            commit: found.commit,
            confidence: match found.confidence {
                Confidence::Low => "low",
                Confidence::Medium => "medium",
                Confidence::High => "high",
            },
            description: found.description,
            digest: found.digest,
            encoded: found.encoded,
            end_column: number(found.end_column),
            end_line: number(found.end_line),
            line: number(found.line),
            path: found.path,
            rule: found.rule,
            secret: found.secret,
        }
    }
}

#[napi(object, object_from_js = false)]
pub struct ChangedText {
    pub added: Vec<(u32, u32)>,
    pub commit: Option<String>,
    pub path: String,
    pub text: String,
}

impl From<h56m_core::ChangedText> for ChangedText {
    fn from(changed: h56m_core::ChangedText) -> Self {
        let added = changed.added.into_iter();
        Self {
            added: added
                .map(|(first, last)| (number(first), number(last)))
                .collect(),
            commit: changed.commit,
            path: changed.path,
            text: changed.text,
        }
    }
}

#[napi(object, object_from_js = false)]
pub struct Message {
    pub commit: String,
    pub text: String,
}

impl From<h56m_core::Message> for Message {
    fn from(message: h56m_core::Message) -> Self {
        Self {
            commit: message.commit,
            text: message.text,
        }
    }
}

#[napi]
pub struct GitChanges {
    changes: Changes,
}

#[napi]
impl GitChanges {
    #[napi(constructor)]
    pub fn new(input: GitInput) -> Result<Self> {
        let GitInput { root, source } = input;
        let _entered = info_span!("h56m.changes", "h56m.root" = root.as_str()).entered();
        let source: GitSource = serde_json::from_value(source).map_err(failed)?;
        Ok(Self {
            changes: Changes::read(Path::new(&root), &source).map_err(failed)?,
        })
    }

    #[napi]
    pub fn paths(&self) -> Vec<&str> {
        self.changes.paths().into_iter().collect()
    }

    #[napi]
    pub fn commits(&self) -> Option<u32> {
        self.changes.commits().map(number)
    }

    #[napi]
    pub fn texts(&self, input: PathsInput) -> Result<Vec<ChangedText>> {
        let PathsInput { paths } = input;
        let _entered = info_span!("h56m.texts").entered();
        let paths = paths.iter().map(String::as_str).collect();
        each(self.changes.texts(&paths))
    }

    #[napi]
    pub fn messages(&self) -> Result<Vec<Message>> {
        let _entered = info_span!("h56m.messages").entered();
        each(self.changes.messages())
    }
}

#[napi]
pub struct SecretDetector {
    detector: Detector,
}

#[napi]
impl SecretDetector {
    #[napi(constructor)]
    pub fn new(input: DetectorInput) -> Result<Self> {
        let DetectorInput { config, ignored } = input;
        let _entered = info_span!("h56m.detector").entered();
        Ok(Self {
            detector: Detector::new(&config, ignored).map_err(failed)?,
        })
    }

    #[napi]
    pub fn scan(&self, input: TextInput) -> Result<Vec<Finding>> {
        let TextInput { path, text } = input;
        let _entered = info_span!("h56m.scan", "code.file.path" = path.as_str()).entered();
        each(self.detector.scan(&path, text.as_bytes()))
    }

    #[napi]
    pub fn scan_files(&self, input: FilesInput) -> Result<Vec<Finding>> {
        let FilesInput { root, paths } = input;
        let _entered = info_span!("h56m.files", "h56m.root" = root.as_str()).entered();
        each(self.detector.scan_files(Path::new(&root), &paths))
    }

    #[napi]
    pub fn scan_changes(&self, from: &GitChanges, input: PathsInput) -> Result<Vec<Finding>> {
        let PathsInput { paths } = input;
        let _entered = info_span!("h56m.changes.scan").entered();
        let paths = paths.iter().map(String::as_str).collect();
        each(self.detector.scan_changes(&from.changes, &paths))
    }
}
