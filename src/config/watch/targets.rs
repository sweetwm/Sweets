use std::{
    ffi::OsString,
    fs,
    os::{fd::AsFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};

use nix::{
    errno::Errno,
    sys::inotify::{AddWatchFlags, InitFlags, Inotify, WatchDescriptor},
};
use tracing::debug;

pub(super) struct WatchSet {
    inotify: Inotify,
    directories: Vec<WatchDirectory>,
    coverage: WatchCoverage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum WatchCoverage {
    Complete,
    Partial,
}

struct WatchDirectory {
    descriptor: WatchDescriptor,
    names: Vec<OsString>,
}

struct WatchRequest {
    path: PathBuf,
    names: Vec<OsString>,
}

impl WatchSet {
    pub(super) fn new(paths: &[PathBuf]) -> nix::Result<Self> {
        let inotify = Inotify::init(InitFlags::IN_NONBLOCK | InitFlags::IN_CLOEXEC)?;
        let mut targets = Vec::new();
        let mut every_path_resolved = true;
        for path in paths {
            match watch_target(path) {
                Some(target) => push_unique_target(&mut targets, target),
                None => every_path_resolved = false,
            }
            if let Ok(canonical) = path.canonicalize()
                && canonical != *path
            {
                match watch_target(&canonical) {
                    Some(target) => push_unique_target(&mut targets, target),
                    None => every_path_resolved = false,
                }
            }
        }

        let mut requested_directories: Vec<WatchRequest> = Vec::new();
        for target in targets {
            if let Some(request) = requested_directories
                .iter_mut()
                .find(|request| request.path == target.directory)
            {
                if !request.names.contains(&target.name) {
                    request.names.push(target.name);
                }
            } else {
                requested_directories.push(WatchRequest {
                    path: target.directory,
                    names: vec![target.name],
                });
            }
        }

        let mut directories: Vec<WatchDirectory> = Vec::new();
        let requested_directory_count = requested_directories.len();
        let mut watched_directory_count = 0;
        for request in requested_directories {
            match inotify.add_watch(&request.path, watch_mask()) {
                // a symlinked path to an already watched directory gets the same descriptor
                Ok(descriptor) => {
                    watched_directory_count += 1;
                    match directories
                        .iter_mut()
                        .find(|directory| directory.descriptor == descriptor)
                    {
                        Some(directory) => directory.names.extend(request.names),
                        None => directories.push(WatchDirectory {
                            descriptor,
                            names: request.names,
                        }),
                    }
                }
                Err(error) => debug!(
                    path = %request.path.display(),
                    %error,
                    "could not watch config directory"
                ),
            }
        }
        let coverage = watch_coverage(
            every_path_resolved,
            requested_directory_count,
            watched_directory_count,
        );
        Ok(Self {
            inotify,
            directories,
            coverage,
        })
    }

    pub(super) fn is_active(&self) -> bool {
        !self.directories.is_empty()
    }

    pub(super) fn coverage(&self) -> WatchCoverage {
        self.coverage
    }

    pub(super) fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.inotify.as_fd()
    }

    pub(super) fn drain_relevant(&self) -> bool {
        let mut relevant = false;
        loop {
            match self.inotify.read_events() {
                Ok(events) => {
                    relevant |= events.into_iter().any(|event| {
                        if event.mask.contains(AddWatchFlags::IN_Q_OVERFLOW) {
                            return true;
                        }
                        let Some(directory) = self
                            .directories
                            .iter()
                            .find(|directory| directory.descriptor == event.wd)
                        else {
                            return false;
                        };
                        if event.mask.intersects(
                            AddWatchFlags::IN_DELETE_SELF
                                | AddWatchFlags::IN_MOVE_SELF
                                | AddWatchFlags::IN_IGNORED
                                | AddWatchFlags::IN_UNMOUNT,
                        ) {
                            return true;
                        }
                        event
                            .name
                            .is_some_and(|name| directory.names.contains(&name))
                    });
                }
                Err(Errno::EAGAIN) => return relevant,
                Err(error) => {
                    debug!(%error, "could not drain config filesystem events");
                    return true;
                }
            }
        }
    }
}

fn push_unique_target(targets: &mut Vec<WatchTarget>, target: WatchTarget) {
    if !targets.contains(&target) {
        targets.push(target);
    }
}

fn watch_coverage(
    every_path_resolved: bool,
    requested_directories: usize,
    watched_directories: usize,
) -> WatchCoverage {
    if every_path_resolved && requested_directories == watched_directories {
        WatchCoverage::Complete
    } else {
        WatchCoverage::Partial
    }
}

#[derive(Eq, PartialEq)]
struct WatchTarget {
    directory: PathBuf,
    name: OsString,
}

fn watch_target(path: &Path) -> Option<WatchTarget> {
    let parent = path.parent()?;
    if parent.is_dir() {
        return Some(WatchTarget {
            directory: parent.to_path_buf(),
            name: path.file_name()?.to_os_string(),
        });
    }

    let mut ancestor = parent;
    while let Some(next) = ancestor.parent() {
        if next.is_dir() {
            let name = parent.strip_prefix(next).ok()?.components().next()?;
            return Some(WatchTarget {
                directory: next.to_path_buf(),
                name: name.as_os_str().to_os_string(),
            });
        }
        ancestor = next;
    }
    None
}

fn watch_mask() -> AddWatchFlags {
    AddWatchFlags::IN_CLOSE_WRITE
        | AddWatchFlags::IN_CREATE
        | AddWatchFlags::IN_DELETE
        | AddWatchFlags::IN_MOVED_FROM
        | AddWatchFlags::IN_MOVED_TO
        | AddWatchFlags::IN_ATTRIB
        | AddWatchFlags::IN_DELETE_SELF
        | AddWatchFlags::IN_MOVE_SELF
}

#[derive(Eq, PartialEq)]
pub(super) struct FileStamps(Vec<FileStamp>);

impl FileStamps {
    pub(super) fn read(paths: &[PathBuf]) -> Self {
        Self(paths.iter().map(|path| FileStamp::read(path)).collect())
    }
}

#[derive(Eq, PartialEq)]
struct FileStamp {
    canonical: Option<PathBuf>,
    observed: Option<FileIdentity>,
    target: Option<FileIdentity>,
}

impl FileStamp {
    fn read(path: &Path) -> Self {
        let canonical = path.canonicalize().ok();
        let observed = fs::symlink_metadata(path).ok();
        let target = canonical
            .as_deref()
            .and_then(|path| fs::metadata(path).ok());
        Self {
            canonical,
            observed: observed.as_ref().map(FileIdentity::from),
            target: target
                .as_ref()
                .filter(|metadata| metadata.is_file())
                .map(FileIdentity::from),
        }
    }
}

#[derive(Eq, PartialEq)]
struct FileIdentity {
    device: u64,
    inode: u64,
    size: u64,
    mode: u32,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl From<&fs::Metadata> for FileIdentity {
    fn from(metadata: &fs::Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.size(),
            mode: metadata.mode(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{error::Error, fs, process, time::SystemTime};

    use super::{FileStamps, WatchCoverage, WatchSet, watch_coverage};

    #[test]
    fn coverage_requires_every_resolved_target_directory() {
        assert_eq!(watch_coverage(true, 2, 2), WatchCoverage::Complete);
        assert_eq!(watch_coverage(true, 2, 1), WatchCoverage::Partial);
        assert_eq!(watch_coverage(false, 1, 1), WatchCoverage::Partial);
    }

    #[test]
    fn watches_direct_writes_atomic_replacements_and_deletions() -> Result<(), Box<dyn Error>> {
        let directory = test_directory()?;
        let path = directory.join("sweets.lua");
        fs::write(&path, "first")?;
        let watcher = WatchSet::new(std::slice::from_ref(&path))?;

        fs::write(&path, "second")?;
        assert!(watcher.drain_relevant());

        let replacement = directory.join(".sweets.lua.tmp");
        fs::write(&replacement, "third")?;
        fs::rename(&replacement, &path)?;
        assert!(watcher.drain_relevant());

        fs::remove_file(&path)?;
        assert!(watcher.drain_relevant());
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn ignores_unrelated_files_in_a_watched_directory() -> Result<(), Box<dyn Error>> {
        let directory = test_directory()?;
        let path = directory.join("sweets.lua");
        fs::write(&path, "config")?;
        let watcher = WatchSet::new(std::slice::from_ref(&path))?;

        fs::write(directory.join("notes.txt"), "unrelated")?;
        assert!(!watcher.drain_relevant());
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn watches_creation_through_a_missing_config_directory() -> Result<(), Box<dyn Error>> {
        let directory = test_directory()?;
        let config_directory = directory.join("sweets");
        let path = config_directory.join("sweets.lua");
        let watcher = WatchSet::new(std::slice::from_ref(&path))?;

        fs::create_dir(&config_directory)?;
        assert!(watcher.drain_relevant());
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn watches_an_include_in_a_config_directory_reached_through_a_symlink()
    -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::symlink;

        // home-manager links the config directory, so the root and its includes
        // arrive as both the linked and the canonical path of one directory
        let directory = test_directory()?;
        let real = directory.join("real");
        fs::create_dir(&real)?;
        fs::write(real.join("sweets.lua"), "root")?;
        fs::write(real.join("monitors.lua"), "include")?;
        let link = directory.join("sweets");
        symlink(&real, &link)?;
        let paths = [
            link.join("sweets.lua"),
            real.join("sweets.lua"),
            real.join("monitors.lua"),
        ];
        let watcher = WatchSet::new(&paths)?;
        assert_eq!(watcher.coverage(), WatchCoverage::Complete);

        fs::write(real.join("monitors.lua"), "changed")?;
        assert!(watcher.drain_relevant());
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn stamps_detect_content_and_symlink_target_changes() -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let directory = test_directory()?;
        let _cleanup = TestDirectory(directory.clone());
        let first = directory.join("first.lua");
        let second = directory.join("second.lua");
        let link = directory.join("sweets.lua");
        fs::write(&first, "first")?;
        fs::write(&second, "second")?;
        symlink(&first, &link)?;
        let initial = FileStamps::read(std::slice::from_ref(&link));

        fs::write(&first, "first changed")?;
        let content_changed = FileStamps::read(std::slice::from_ref(&link));
        assert!(initial != content_changed);

        fs::remove_file(&link)?;
        symlink(&second, &link)?;
        let target_changed = FileStamps::read(std::slice::from_ref(&link));
        assert!(content_changed != target_changed);
        fs::set_permissions(&second, fs::Permissions::from_mode(0o400))?;
        assert!(target_changed != FileStamps::read(std::slice::from_ref(&link)));
        fs::remove_file(&first)?;
        fs::remove_file(&second)?;
        let absent_target = FileStamps::read(std::slice::from_ref(&link));
        fs::remove_file(&link)?;
        symlink(&first, &link)?;
        assert!(absent_target != FileStamps::read(std::slice::from_ref(&link)));
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    fn test_directory() -> Result<std::path::PathBuf, Box<dyn Error>> {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("sweets-hot-reload-{}-{nanos}", process::id()));
        fs::create_dir(&directory)?;
        Ok(directory)
    }

    struct TestDirectory(std::path::PathBuf);

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
