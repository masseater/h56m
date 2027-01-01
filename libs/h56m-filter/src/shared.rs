use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use anyhow::{Result, anyhow};

#[derive(Debug)]
pub struct Shared<T> {
    sources: Vec<String>,
    built: OnceLock<Result<T, String>>,
}

impl<T> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        self.sources == other.sources
    }
}

impl<T> Shared<T> {
    pub fn sources(&self) -> &[String] {
        &self.sources
    }

    pub fn get(&self, build: impl FnOnce(&[String]) -> Result<T>) -> Result<&T> {
        self.built
            .get_or_init(|| build(&self.sources).map_err(|error| error.to_string()))
            .as_ref()
            .map_err(|error| anyhow!("{error}"))
    }
}

pub type Interned<T> = HashMap<Vec<String>, Arc<Shared<T>>>;

pub fn intern<T>(
    known: &mut Interned<T>,
    sources: Vec<String>,
    check: impl FnOnce(&[String]) -> Result<()>,
) -> Result<Arc<Shared<T>>> {
    if let Some(shared) = known.get(&sources) {
        return Ok(Arc::clone(shared));
    }
    check(&sources)?;
    let shared = Arc::new(Shared {
        sources: sources.clone(),
        built: OnceLock::new(),
    });
    known.insert(sources, Arc::clone(&shared));
    Ok(shared)
}
