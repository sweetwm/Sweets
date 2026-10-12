use std::{
    collections::HashSet,
    fs::{self, File, Metadata},
    io::{self, Read},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Component, Path, PathBuf},
};

use crate::{
    ConfigSourceGraph,
    source::{CONFIG_INCLUDE_DEPTH_LIMIT, CONFIG_SOURCE_AGGREGATE_BYTES, CONFIG_SOURCE_FILE_LIMIT},
};

pub(crate) const MAX_SOURCE_BYTES: u64 = 256 * 1024;
const MAX_CANONICAL_PATH_BYTES: usize = 4_096;

pub(crate) struct SourceLoader {
    graph: ConfigSourceGraph,
    stack: Vec<SourceFrame>,
    loaded: HashSet<PathBuf>,
    stamps: Vec<SourceStamp>,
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
            aggregate_bytes: 0,
            failure_path: None,
            source_limit_failure: false,
        }
    }

    pub(crate) fn enter_root(&mut self, path: &Path) -> Result<SourceFile, String> {
        let observed = absolute_lexical(path)?;
        let canonical = self.resolve_source(observed, None)?;
        let source = self.read_source(canonical, MAX_SOURCE_BYTES)?;
        let root = source
            .canonical
            .parent()
            .ok_or_else(|| "configuration root has no parent directory".to_owned())?
            .to_path_buf();
        self.push(source.canonical.clone(), root)?;
        Ok(source)
    }

    pub(crate) fn enter_include(&mut self, argument: &str) -> Result<SourceFile, String> {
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
        validate_path_length(&observed)?;
        let canonical = self.resolve_source(observed, Some(&root))?;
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
        Ok(source)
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
        validate_path_length(&observed)?;
        let canonical = self.resolve_source(observed, Some(&root))?;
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
        for source in self.graph.sources() {
            let Some(canonical) = source.canonical() else {
                continue;
            };
            let current = source.observed().canonicalize().map_err(|error| {
                format!(
                    "configuration source changed during evaluation at {}: {error}",
                    source.observed().display()
                )
            })?;
            if current != canonical {
                return Err(format!(
                    "configuration symlink changed during evaluation at {}; retry after saves settle",
                    source.observed().display()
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
    ) -> Result<PathBuf, String> {
        let graph_index = self.graph.record_attempt(observed.clone());
        let canonical = observed.canonicalize().map_err(|error| {
            self.mark_failure(&observed);
            if error.kind() == io::ErrorKind::NotFound {
                self.graph.mark_missing(graph_index);
            }
            format!(
                "cannot resolve configuration source {}: {error}",
                observed.display()
            )
        })?;
        validate_path_length(&canonical)?;
        if permitted_root.is_some_and(|root| !canonical.starts_with(root)) {
            self.mark_failure(&observed);
            return Err(format!(
                "include target escapes permitted root {}",
                permitted_root.unwrap_or(Path::new("")).display()
            ));
        }
        self.graph.resolve(graph_index, canonical.clone());
        Ok(canonical)
    }

    fn read_source(&mut self, canonical: PathBuf, limit: u64) -> Result<SourceFile, String> {
        let file = File::open(&canonical).map_err(|error| {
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

fn absolute_lexical(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(format!(
            "configuration path must be absolute: {}",
            path.display()
        ));
    }
    validate_path_length(path)?;
    Ok(path.to_path_buf())
}

fn validate_relative(argument: &str) -> Result<(), String> {
    if argument.is_empty() {
        return Err("include path must not be empty".to_owned());
    }
    let path = Path::new(argument);
    if path.is_absolute() {
        return Err("include path must be relative".to_owned());
    }
    if path.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err("include path must not contain `..` or escape its root".to_owned());
    }
    validate_path_length(path)
}

fn validate_path_length(path: &Path) -> Result<(), String> {
    if path.as_os_str().as_bytes().len() > MAX_CANONICAL_PATH_BYTES {
        return Err(format!(
            "configuration path exceeds {MAX_CANONICAL_PATH_BYTES} bytes"
        ));
    }
    Ok(())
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

struct SourceStamp {
    path: PathBuf,
    device: u64,
    inode: u64,
    size: u64,
    modified_seconds: i64,
    modified_nanoseconds: i64,
}

impl SourceStamp {
    fn new(path: PathBuf, metadata: &Metadata) -> Self {
        Self {
            path,
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.size(),
            modified_seconds: metadata.mtime(),
            modified_nanoseconds: metadata.mtime_nsec(),
        }
    }

    fn matches(&self, metadata: &Metadata) -> bool {
        self.device == metadata.dev()
            && self.inode == metadata.ino()
            && self.size == metadata.size()
            && self.modified_seconds == metadata.mtime()
            && self.modified_nanoseconds == metadata.mtime_nsec()
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
    };

    use super::SourceLoader;

    static TEST_ID: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn source_replacement_during_evaluation_is_retryable() {
        use std::os::unix::fs::symlink;

        let id = TEST_ID.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "sweets-config-source-stamp-{}-{id}",
            std::process::id()
        ));
        fs::create_dir(&directory)
            .unwrap_or_else(|error| panic!("failed to create fixture: {error}"));
        let path = directory.join("sweets.lua");
        fs::write(&path, "sweets.gaps({ inner = 1 })")
            .unwrap_or_else(|error| panic!("failed to write fixture: {error}"));

        let mut loader = SourceLoader::new();
        loader
            .enter_root(&path)
            .unwrap_or_else(|error| panic!("failed to read fixture: {error}"));
        fs::write(&path, "sweets.gaps({ inner = 222 })")
            .unwrap_or_else(|error| panic!("failed to replace fixture: {error}"));
        assert!(loader.verify_unchanged().is_err());

        let first = directory.join("first.lua");
        let second = directory.join("second.lua");
        let link = directory.join("linked.lua");
        fs::write(&first, "sweets.gaps({ inner = 1 })")
            .unwrap_or_else(|error| panic!("failed to write first target: {error}"));
        fs::write(&second, "sweets.gaps({ inner = 2 })")
            .unwrap_or_else(|error| panic!("failed to write second target: {error}"));
        symlink(&first, &link)
            .unwrap_or_else(|error| panic!("failed to create source link: {error}"));
        let mut linked_loader = SourceLoader::new();
        linked_loader
            .enter_root(&link)
            .unwrap_or_else(|error| panic!("failed to read linked fixture: {error}"));
        fs::remove_file(&link)
            .unwrap_or_else(|error| panic!("failed to remove source link: {error}"));
        symlink(&second, &link)
            .unwrap_or_else(|error| panic!("failed to retarget source link: {error}"));
        assert!(linked_loader.verify_unchanged().is_err());

        fs::remove_dir_all(directory)
            .unwrap_or_else(|error| panic!("failed to remove fixture: {error}"));
    }
}
