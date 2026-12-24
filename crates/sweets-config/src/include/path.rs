use std::{
    collections::VecDeque,
    fs::{self, Metadata},
    io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Component, Path, PathBuf},
};

const MAX_CANONICAL_PATH_BYTES: usize = 4_096;
const MAX_SYMLINKS: usize = 40;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PathStamp {
    pub(crate) observed: PathBuf,
    pub(super) target: PathBuf,
    pub(super) present: bool,
    pub(super) dependencies: Vec<PathBuf>,
}

impl PathStamp {
    pub(crate) fn read(observed: &Path) -> Result<Self, String> {
        validate_path_length(observed)?;
        let canonical = canonical_target(observed)?;
        let (target, mut dependencies) = resolve_path(observed)?;
        if canonical != canonical_target(observed)?
            || canonical
                .as_ref()
                .is_some_and(|canonical| *canonical != target)
        {
            return Err(
                "configuration path changed while resolving; retry after saves settle".to_owned(),
            );
        }
        if target != observed && !dependencies.contains(&target) {
            dependencies.push(target.clone());
        }
        Ok(Self {
            observed: observed.to_path_buf(),
            target,
            present: canonical.is_some(),
            dependencies,
        })
    }
}

fn canonical_target(path: &Path) -> Result<Option<PathBuf>, String> {
    match path.canonicalize() {
        Ok(path) => Ok(Some(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

// missing leaves still need their symlink targets confined and watched
fn resolve_path(observed: &Path) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let mut pending = observed
        .components()
        .map(|component| component.as_os_str().to_os_string())
        .collect::<VecDeque<_>>();
    let mut resolved = PathBuf::new();
    let mut dependencies = Vec::new();
    let mut symlinks = 0;
    let mut missing_prefix = false;
    while let Some(component) = pending.pop_front() {
        match Path::new(&component).components().next() {
            Some(Component::RootDir) => resolved = PathBuf::from("/"),
            Some(Component::ParentDir) => {
                resolved.pop();
            }
            Some(Component::Normal(name)) => {
                let next = resolved.join(name);
                validate_path_length(&next)?;
                match fs::symlink_metadata(&next) {
                    Ok(metadata) if metadata.file_type().is_symlink() => {
                        symlinks += 1;
                        if symlinks > MAX_SYMLINKS {
                            return Err("configuration path exceeds the symlink limit".to_owned());
                        }
                        let target = fs::read_link(&next).map_err(|error| error.to_string())?;
                        validate_path_length(&target)?;
                        if !dependencies.contains(&next) {
                            dependencies.push(next);
                        }
                        for component in target.components().rev() {
                            pending.push_front(component.as_os_str().to_os_string());
                        }
                    }
                    Ok(_) => resolved = next,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        if !missing_prefix {
                            dependencies.push(next.clone());
                            missing_prefix = true;
                        }
                        resolved = next;
                    }
                    Err(error) => return Err(error.to_string()),
                }
            }
            _ => {}
        }
    }
    Ok((resolved, dependencies))
}

pub(super) fn absolute_lexical(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(format!(
            "configuration path must be absolute: {}",
            path.display()
        ));
    }
    validate_path_length(path)?;
    Ok(path.to_path_buf())
}

pub(super) fn validate_relative(argument: &str) -> Result<(), String> {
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SourceStamp {
    pub(crate) path: PathBuf,
    device: u64,
    inode: u64,
    size: u64,
    modified_seconds: i64,
    modified_nanoseconds: i64,
    changed_seconds: i64,
    changed_nanoseconds: i64,
}

impl SourceStamp {
    pub(super) fn new(path: PathBuf, metadata: &Metadata) -> Self {
        Self {
            path,
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.size(),
            modified_seconds: metadata.mtime(),
            modified_nanoseconds: metadata.mtime_nsec(),
            changed_seconds: metadata.ctime(),
            changed_nanoseconds: metadata.ctime_nsec(),
        }
    }

    pub(crate) fn matches(&self, metadata: &Metadata) -> bool {
        self.device == metadata.dev()
            && self.inode == metadata.ino()
            && self.size == metadata.size()
            && self.modified_seconds == metadata.mtime()
            && self.modified_nanoseconds == metadata.mtime_nsec()
            && self.changed_seconds == metadata.ctime()
            && self.changed_nanoseconds == metadata.ctime_nsec()
    }
}
