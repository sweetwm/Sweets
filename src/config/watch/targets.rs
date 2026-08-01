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
}

struct WatchDirectory {
    descriptor: WatchDescriptor,
    path: PathBuf,
    names: Vec<OsString>,
}

impl WatchSet {
    pub(super) fn new(paths: &[PathBuf]) -> nix::Result<Self> {
        let inotify = Inotify::init(InitFlags::IN_NONBLOCK | InitFlags::IN_CLOEXEC)?;
        let mut targets = paths
            .iter()
            .filter_map(|path| watch_target(path))
            .collect::<Vec<_>>();
        for path in paths {
            if let Ok(canonical) = path.canonicalize()
                && canonical != *path
                && let Some(target) = watch_target(&canonical)
                && !targets.contains(&target)
            {
                targets.push(target);
            }
        }

        let mut directories: Vec<WatchDirectory> = Vec::new();
        for target in targets {
            if let Some(directory) = directories
                .iter_mut()
                .find(|directory| directory.path == target.directory)
            {
                if !directory.names.contains(&target.name) {
                    directory.names.push(target.name);
                }
                continue;
            }
            match inotify.add_watch(&target.directory, watch_mask()) {
                Ok(descriptor) => directories.push(WatchDirectory {
                    descriptor,
                    path: target.directory,
                    names: vec![target.name],
                }),
                Err(error) => debug!(
                    path = %target.directory.display(),
                    %error,
                    "could not watch config directory"
                ),
            }
        }
        Ok(Self {
            inotify,
            directories,
        })
    }

    pub(super) fn is_active(&self) -> bool {
        !self.directories.is_empty()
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
    device: u64,
    inode: u64,
    size: u64,
    modified_seconds: i64,
    modified_nanoseconds: i64,
}

impl FileStamp {
    fn read(path: &Path) -> Self {
        let canonical = path.canonicalize().ok();
        let metadata = canonical
            .as_deref()
            .and_then(|path| fs::metadata(path).ok());
        Self {
            canonical,
            device: metadata.as_ref().map(MetadataExt::dev).unwrap_or_default(),
            inode: metadata.as_ref().map(MetadataExt::ino).unwrap_or_default(),
            size: metadata.as_ref().map(MetadataExt::size).unwrap_or_default(),
            modified_seconds: metadata
                .as_ref()
                .map(MetadataExt::mtime)
                .unwrap_or_default(),
            modified_nanoseconds: metadata
                .as_ref()
                .map(MetadataExt::mtime_nsec)
                .unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{error::Error, fs, process, time::SystemTime};

    use super::{FileStamps, WatchSet};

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
    fn stamps_detect_content_and_symlink_target_changes() -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::symlink;

        let directory = test_directory()?;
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
}
