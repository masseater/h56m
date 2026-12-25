use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use anyhow::{Result, anyhow};

#[derive(Debug)]
pub struct Shared<T> {
    sources: Vec<String>,
    built: OnceLock<Result<T, String>>,
}

impl<T> Shared<T> {
    pub fn get(&self, build: impl FnOnce(&[String]) -> Result<T>) -> Result<&T> {
        self.built
            .get_or_init(|| build(&self.sources).map_err(|error| error.to_string()))
            .as_ref()
            .map_err(|error| anyhow!("{error}"))
    }
}

pub type Interned<T> = HashMap<Vec<String>, Arc<Shared<T>>>;

pub fn intern<T>(known: &mut Interned<T>, sources: Vec<String>) -> Arc<Shared<T>> {
    if let Some(shared) = known.get(&sources) {
        return Arc::clone(shared);
    }
    let shared = Arc::new(Shared {
        sources: sources.clone(),
        built: OnceLock::new(),
    });
    known.insert(sources, Arc::clone(&shared));
    shared
}
