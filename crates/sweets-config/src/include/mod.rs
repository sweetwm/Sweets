pub(crate) mod lua;
mod managed;
mod path;

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use crate::{
    ConfigSourceGraph,
    source::{CONFIG_INCLUDE_DEPTH_LIMIT, CONFIG_SOURCE_AGGREGATE_BYTES, CONFIG_SOURCE_FILE_LIMIT},
};

use self::path::{PathStamp, SourceStamp, absolute_lexical, validate_relative};
pub(crate) use managed::has_managed_marker;

pub(crate) const MAX_SOURCE_BYTES: u64 = 256 * 1024;

pub(crate) struct SourceLoader {
    graph: ConfigSourceGraph,
    stack: Vec<SourceFrame>,
    loaded: HashSet<PathBuf>,
    stamps: Vec<SourceStamp>,
    paths: Vec<PathStamp>,
    managed_roots: Vec<PathBuf>,
    managed_watch_paths: Vec<PathBuf>,
    aggregate_bytes: u64,
    failure_path: Option<PathBuf>,
    source_limit_failure: bool,
}

struct SourceFrame {
    canonical: PathBuf,
    root: PathBuf,
}

pub(crate) struct SourceFile {
    pub(crate) canonical: PathBuf,
    pub(crate) bytes: Vec<u8>,
}

impl SourceLoader {
    pub(crate) fn new() -> Self {
        Self {
            graph: ConfigSourceGraph::default(),
            stack: Vec::new(),
            loaded: HashSet::new(),
            stamps: Vec::new(),
            paths: Vec::new(),
            managed_roots: Vec::new(),
            managed_watch_paths: Vec::new(),
            aggregate_bytes: 0,
            failure_path: None,
            source_limit_failure: false,
        }
    }

    pub(crate) fn enter_root(&mut self, path: &Path) -> Result<SourceFile, String> {
        let observed = absolute_lexical(path)?;
        let canonical = self.require_source(observed, None)?;
        let source = self.read_source(canonical, MAX_SOURCE_BYTES)?;
        let root = source
            .canonical
            .parent()
            .ok_or_else(|| "configuration root has no parent directory".to_owned())?
            .to_path_buf();
        self.push(source.canonical.clone(), root)?;
        Ok(source)
    }

    pub(crate) fn enter_include(
        &mut self,
        argument: &str,
        optional: bool,
    ) -> Result<Option<SourceFile>, String> {
        if self.stack.len().saturating_sub(1) >= CONFIG_INCLUDE_DEPTH_LIMIT {
            return Err(format!(
                "include nesting exceeds the {CONFIG_INCLUDE_DEPTH_LIMIT}-file depth limit"
            ));
        }
        let frame = self
            .stack
            .last()
            .ok_or_else(|| "sweets.include is unavailable without a file source".to_owned())?;
        let including_path = frame.canonical.clone();
        let root = frame.root.clone();
        validate_relative(argument)?;
        let observed = including_path
            .parent()
            .ok_or_else(|| "including source has no parent directory".to_owned())?
            .join(argument);
        let canonical = if optional {
            let Some(canonical) = self.resolve_source(observed, Some(&root))? else {
                return Ok(None);
            };
            canonical
        } else {
            self.require_source(observed, Some(&root))?
        };
        if self.managed_roots.contains(&canonical) {
            self.mark_failure(&canonical);
            return Err(
                "managed settings are loaded automatically and cannot be included".to_owned(),
            );
        }
        if self.loaded.contains(&canonical) {
            let cycle = self.stack.iter().any(|entry| entry.canonical == canonical);
            return Err(format!(
                "{}: {}",
                if cycle {
                    "include cycle"
                } else {
                    "source included more than once"
                },
                self.chain(&canonical)
            ));
        }
        let source = self.read_source(canonical, MAX_SOURCE_BYTES)?;
        self.push(source.canonical.clone(), root)?;
        Ok(Some(source))
    }

    /// reads a non-Lua file named relative to the current source, under the
    /// same root, limits and change stamps as an include; one file may be read
    /// more than once
    pub(crate) fn read_asset(&mut self, argument: &str, limit: u64) -> Result<SourceFile, String> {
        let frame = self.stack.last().ok_or_else(|| {
            "a shader path requires a configuration loaded from a file".to_owned()
        })?;
        let including_path = frame.canonical.clone();
        let root = frame.root.clone();
        validate_relative(argument)?;
        let observed = including_path
            .parent()
            .ok_or_else(|| "including source has no parent directory".to_owned())?
            .join(argument);
        let canonical = self.require_source(observed, Some(&root))?;
        self.read_source(canonical, limit)
    }

    pub(crate) fn leave(&mut self) {
        self.stack.pop();
    }

    pub(crate) fn mark_failure(&mut self, path: &Path) {
        if self.failure_path.is_none() {
            self.failure_path = Some(path.to_path_buf());
        }
    }

    pub(crate) fn failure_path(&self) -> Option<&Path> {
        self.failure_path.as_deref()
    }

    pub(crate) fn failure_is_source_limit(&self) -> bool {
        self.source_limit_failure
    }

    pub(crate) fn verify_unchanged(&self) -> Result<(), String> {
        for stamp in &self.paths {
            let current = PathStamp::read(&stamp.observed).map_err(|error| {
                format!(
                    "configuration source changed during evaluation at {}: {error}",
                    stamp.observed.display()
                )
            })?;
            if current != *stamp {
                return Err(format!(
                    "configuration source changed during evaluation at {}; retry after saves settle",
                    stamp.observed.display()
                ));
            }
        }
        for stamp in &self.stamps {
            let metadata = fs::metadata(&stamp.path).map_err(|error| {
                format!(
                    "configuration source changed during evaluation at {}: {error}",
                    stamp.path.display()
                )
            })?;
            if !stamp.matches(&metadata) {
                return Err(format!(
                    "configuration source changed during evaluation at {}; retry after saves settle",
                    stamp.path.display()
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn graph(&self) -> ConfigSourceGraph {
        self.graph.clone()
    }

    fn resolve_source(
        &mut self,
        observed: PathBuf,
        permitted_root: Option<&Path>,
    ) -> Result<Option<PathBuf>, String> {
        let graph_index = self
            .graph
            .record_attempt(observed.clone())
            .inspect_err(|_| {
                self.mark_failure(&observed);
            })?;
        let stamp = PathStamp::read(&observed).map_err(|error| {
            self.mark_failure(&observed);
            format!(
                "cannot resolve configuration source {}: {error}",
                observed.display()
            )
        })?;
        if permitted_root.is_some_and(|root| !stamp.target.starts_with(root)) {
            self.mark_failure(&observed);
            return Err(format!(
                "include target escapes permitted root {}",
                permitted_root.unwrap_or(Path::new("")).display()
            ));
        }
        let dependencies = stamp
            .dependencies
            .iter()
            .filter(|path| permitted_root.is_none_or(|root| path.starts_with(root)))
            .cloned()
            .collect();
        self.graph.record_dependencies(graph_index, dependencies);
        let canonical = stamp.present.then(|| stamp.target.clone());
        if let Some(canonical) = &canonical {
            self.graph.resolve(graph_index, canonical.clone());
        } else {
            self.graph.mark_missing(graph_index);
        }
        self.record_path(stamp)?;
        Ok(canonical)
    }

    fn record_path(&mut self, stamp: PathStamp) -> Result<(), String> {
        if let Some(previous) = self
            .paths
            .iter()
            .find(|path| path.observed == stamp.observed)
        {
            if *previous != stamp {
                self.mark_failure(&stamp.observed);
                return Err(
                    "configuration source changed during evaluation; retry after saves settle"
                        .to_owned(),
                );
            }
        } else {
            self.paths.push(stamp);
        }
        Ok(())
    }

    fn require_source(
        &mut self,
        observed: PathBuf,
        permitted_root: Option<&Path>,
    ) -> Result<PathBuf, String> {
        self.resolve_source(observed.clone(), permitted_root)?
            .ok_or_else(|| {
                self.mark_failure(&observed);
                format!(
                    "cannot resolve configuration source {}: file not found",
                    observed.display()
                )
            })
    }

    fn read_source(&mut self, canonical: PathBuf, limit: u64) -> Result<SourceFile, String> {
        let regular = fs::metadata(&canonical).map_err(|error| {
            self.mark_failure(&canonical);
            format!("cannot inspect configuration source: {error}")
        })?;
        if !regular.is_file() {
            self.mark_failure(&canonical);
            return Err("configuration source must be a regular file".to_owned());
        }
        let file = open_source(&canonical).map_err(|error| {
            self.mark_failure(&canonical);
            format!("cannot open configuration source: {error}")
        })?;
        let metadata = file.metadata().map_err(|error| {
            self.mark_failure(&canonical);
            format!("cannot inspect configuration source: {error}")
        })?;
        if !metadata.file_type().is_file() {
            self.mark_failure(&canonical);
            return Err("configuration source must be a regular file".to_owned());
        }
        if self.loaded.len() == CONFIG_SOURCE_FILE_LIMIT {
            self.mark_failure(&canonical);
            return Err(format!(
                "configuration source count exceeds {CONFIG_SOURCE_FILE_LIMIT}"
            ));
        }
        if metadata.len() > limit {
            self.mark_failure(&canonical);
            self.source_limit_failure = true;
            return Err(format!(
                "configuration source exceeds the {limit}-byte per-file limit"
            ));
        }
        let next_bytes = self.aggregate_bytes.saturating_add(metadata.len());
        if next_bytes > CONFIG_SOURCE_AGGREGATE_BYTES {
            self.mark_failure(&canonical);
            self.source_limit_failure = true;
            return Err(format!(
                "configuration sources exceed the {CONFIG_SOURCE_AGGREGATE_BYTES}-byte aggregate limit"
            ));
        }
        let bytes = read_bounded(file, limit).map_err(|error| {
            self.mark_failure(&canonical);
            if error.kind() == io::ErrorKind::FileTooLarge {
                self.source_limit_failure = true;
            }
            format!("cannot read configuration source: {error}")
        })?;
        self.aggregate_bytes = self.aggregate_bytes.saturating_add(bytes.len() as u64);
        if self.aggregate_bytes > CONFIG_SOURCE_AGGREGATE_BYTES {
            self.mark_failure(&canonical);
            self.source_limit_failure = true;
            return Err(format!(
                "configuration sources exceed the {CONFIG_SOURCE_AGGREGATE_BYTES}-byte aggregate limit"
            ));
        }
        self.stamps
            .push(SourceStamp::new(canonical.clone(), &metadata));
        Ok(SourceFile { canonical, bytes })
    }

    fn push(&mut self, canonical: PathBuf, root: PathBuf) -> Result<(), String> {
        if !self.loaded.insert(canonical.clone()) {
            return Err(format!(
                "configuration source loaded more than once: {}",
                self.chain(&canonical)
            ));
        }
        self.stack.push(SourceFrame { canonical, root });
        Ok(())
    }

    fn chain(&self, leaf: &Path) -> String {
        self.stack
            .iter()
            .map(|entry| entry.canonical.as_path())
            .chain(std::iter::once(leaf))
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(" -> ")
    }
}

fn open_source(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)
}

fn read_bounded(file: File, limit: u64) -> io::Result<Vec<u8>> {
    let mut source = Vec::new();
    file.take(limit + 1).read_to_end(&mut source)?;
    if source.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "configuration source grew beyond its per-file limit",
        ));
    }
    Ok(source)
}

#[cfg(test)]
mod tests;
