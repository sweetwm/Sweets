use std::path::{Path, PathBuf};

/// Maximum number of files participating in one configuration candidate.
pub const CONFIG_SOURCE_FILE_LIMIT: usize = 32;
/// Maximum nesting depth below a root configuration file.
pub const CONFIG_INCLUDE_DEPTH_LIMIT: usize = 16;
/// Maximum aggregate bytes read across all roots and includes.
pub const CONFIG_SOURCE_AGGREGATE_BYTES: u64 = 512 * 1024;

/// One safely observed path in a configuration candidate's source graph.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigSource {
    observed: PathBuf,
    canonical: Option<PathBuf>,
    retry_on_creation: bool,
}

impl ConfigSource {
    pub(crate) fn new(observed: PathBuf, canonical: Option<PathBuf>) -> Self {
        Self {
            observed,
            canonical,
            retry_on_creation: false,
        }
    }

    /// Absolute path resolved from the including source.
    pub fn observed(&self) -> &Path {
        &self.observed
    }

    /// Canonical regular-file target, when resolution succeeded.
    pub fn canonical(&self) -> Option<&Path> {
        self.canonical.as_deref()
    }

    /// Whether creation of the observed missing path should retry the load.
    pub fn retry_on_creation(&self) -> bool {
        self.retry_on_creation
    }
}

/// Bounded files observed while building a successful or failed candidate.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ConfigSourceGraph {
    sources: Vec<ConfigSource>,
}

impl ConfigSourceGraph {
    pub(crate) fn record_attempt(&mut self, observed: PathBuf) -> usize {
        if let Some(index) = self
            .sources
            .iter()
            .position(|source| source.observed == observed)
        {
            return index;
        }
        self.sources.push(ConfigSource::new(observed, None));
        self.sources.len() - 1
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

    /// Sources in first-observed declaration order.
    pub fn sources(&self) -> &[ConfigSource] {
        &self.sources
    }

    /// Observed and canonical paths that should trigger another candidate.
    pub fn watch_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for source in &self.sources {
            push_unique(&mut paths, source.observed.clone());
            if let Some(canonical) = &source.canonical {
                push_unique(&mut paths, canonical.clone());
            }
        }
        paths
    }

    /// Missing observed paths whose creation should retry this candidate.
    pub fn retry_paths(&self) -> Vec<PathBuf> {
        self.sources
            .iter()
            .filter(|source| source.retry_on_creation)
            .map(|source| source.observed.clone())
            .collect()
    }
}

pub(crate) fn push_unique(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.contains(&path) {
        paths.push(path);
    }
}
