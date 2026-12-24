use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::include::path::{PathStamp, SourceStamp};

/// maximum unique source paths, including absent optional sources
pub const CONFIG_SOURCE_FILE_LIMIT: usize = 32;
/// maximum nesting depth below a root configuration file.
pub const CONFIG_INCLUDE_DEPTH_LIMIT: usize = 16;
/// maximum aggregate bytes read across all roots and includes.
pub const CONFIG_SOURCE_AGGREGATE_BYTES: u64 = 512 * 1024;

/// one safely observed path in a configuration candidate's source graph.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigSource {
    observed: PathBuf,
    canonical: Option<PathBuf>,
    retry_on_creation: bool,
    dependencies: Vec<PathBuf>,
}

impl ConfigSource {
    pub(crate) fn new(observed: PathBuf, canonical: Option<PathBuf>) -> Self {
        Self {
            observed,
            canonical,
            retry_on_creation: false,
            dependencies: Vec::new(),
        }
    }

    /// absolute path resolved from the including source.
    pub fn observed(&self) -> &Path {
        &self.observed
    }

    /// resolved target, when resolution succeeded
    pub fn canonical(&self) -> Option<&Path> {
        self.canonical.as_deref()
    }

    /// whether creation of the observed missing path should retry the load.
    pub fn retry_on_creation(&self) -> bool {
        self.retry_on_creation
    }
}

/// bounded source attempts for a successful or failed candidate
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ConfigSourceGraph {
    sources: Vec<ConfigSource>,
    pub(crate) path_stamps: Vec<PathStamp>,
    pub(crate) source_stamps: Vec<SourceStamp>,
}

impl ConfigSourceGraph {
    pub(crate) fn record_attempt(&mut self, observed: PathBuf) -> Result<usize, String> {
        if let Some(index) = self
            .sources
            .iter()
            .position(|source| source.observed == observed)
        {
            return Ok(index);
        }
        if self.sources.len() == CONFIG_SOURCE_FILE_LIMIT {
            return Err(format!(
                "configuration source count exceeds {CONFIG_SOURCE_FILE_LIMIT}"
            ));
        }
        self.sources.push(ConfigSource::new(observed, None));
        Ok(self.sources.len() - 1)
    }

    pub(crate) fn record_dependencies(&mut self, index: usize, dependencies: Vec<PathBuf>) {
        if let Some(source) = self.sources.get_mut(index) {
            source.dependencies = dependencies;
        }
    }

    pub(crate) fn resolve(&mut self, index: usize, canonical: PathBuf) {
        if let Some(source) = self.sources.get_mut(index) {
            source.canonical = Some(canonical);
        }
    }

    pub(crate) fn mark_missing(&mut self, index: usize) {
        if let Some(source) = self.sources.get_mut(index) {
            source.retry_on_creation = true;
        }
    }

    /// sources in first-observed declaration order.
    pub fn sources(&self) -> &[ConfigSource] {
        &self.sources
    }

    /// observed paths and resolved dependencies that can change this candidate
    pub fn watch_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for source in &self.sources {
            push_unique(&mut paths, source.observed.clone());
            if let Some(canonical) = &source.canonical {
                push_unique(&mut paths, canonical.clone());
            }
            for dependency in &source.dependencies {
                push_unique(&mut paths, dependency.clone());
            }
        }
        paths
    }

    /// missing observed paths whose creation should retry this candidate.
    pub fn retry_paths(&self) -> Vec<PathBuf> {
        self.sources
            .iter()
            .filter(|source| source.retry_on_creation)
            .map(|source| source.observed.clone())
            .collect()
    }

    /// compares recorded source observations with the filesystem without reading source contents.
    pub fn verify_unchanged(&self) -> Result<(), String> {
        for stamp in &self.path_stamps {
            let current = PathStamp::read(&stamp.observed)
                .map_err(|error| source_changed(&stamp.observed, &error))?;
            if current != *stamp {
                return Err(source_changed(&stamp.observed, "retry after saves settle"));
            }
        }
        for stamp in &self.source_stamps {
            let metadata = fs::metadata(&stamp.path)
                .map_err(|error| source_changed(&stamp.path, &error.to_string()))?;
            if !stamp.matches(&metadata) {
                return Err(source_changed(&stamp.path, "retry after saves settle"));
            }
        }
        Ok(())
    }
}

fn source_changed(path: &Path, detail: &str) -> String {
    format!(
        "configuration source changed at {}: {detail}",
        path.display()
    )
}

pub(crate) fn push_unique(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.contains(&path) {
        paths.push(path);
    }
}
