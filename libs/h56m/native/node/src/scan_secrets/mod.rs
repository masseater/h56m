use std::path::Path;

use h56m_core::{Changes, Detector, GitSource};
use napi::bindgen_prelude::Result;
use napi_derive::napi;
use serde_json::Value;
use tracing::info_span;

vpa_lintframe::telemetry!();

fn failed(error: impl std::fmt::Display) -> napi::Error {
    napi::Error::from_reason(format!("{error:#}"))
}

fn to_value<T: serde::Serialize>(value: &T) -> Result<Value> {
    serde_json::to_value(value).map_err(failed)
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
        self.changes
            .commits()
            .map(|commits| u32::try_from(commits).unwrap_or(u32::MAX))
    }

    #[napi]
    pub fn texts(&self, input: PathsInput) -> Result<Value> {
        let PathsInput { paths } = input;
        let _entered = info_span!("h56m.texts").entered();
        let paths = paths.iter().map(String::as_str).collect();
        to_value(&self.changes.texts(&paths).map_err(failed)?)
    }

    #[napi]
    pub fn messages(&self) -> Result<Value> {
        let _entered = info_span!("h56m.messages").entered();
        to_value(&self.changes.messages().map_err(failed)?)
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
    pub fn scan(&self, input: TextInput) -> Result<Value> {
        let TextInput { path, text } = input;
        let _entered = info_span!("h56m.scan", "code.file.path" = path.as_str()).entered();
        to_value(&self.detector.scan(&path, text.as_bytes()).map_err(failed)?)
    }

    #[napi]
    pub fn scan_files(&self, input: FilesInput) -> Result<Value> {
        let FilesInput { root, paths } = input;
        let _entered = info_span!("h56m.files", "h56m.root" = root.as_str()).entered();
        to_value(
            &self
                .detector
                .scan_files(Path::new(&root), &paths)
                .map_err(failed)?,
        )
    }

    #[napi]
    pub fn scan_changes(&self, from: &GitChanges, input: PathsInput) -> Result<Value> {
        let PathsInput { paths } = input;
        let _entered = info_span!("h56m.changes.scan").entered();
        let paths = paths.iter().map(String::as_str).collect();
        to_value(
            &self
                .detector
                .scan_changes(&from.changes, &paths)
                .map_err(failed)?,
        )
    }
}
