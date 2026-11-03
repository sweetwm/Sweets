use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    os::{
        fd::{AsFd, AsRawFd, BorrowedFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

use nix::{
    fcntl::{FcntlArg, FdFlag, fcntl},
    sys::event::{EvFlags, EventFilter, FilterFlag, KEvent, Kqueue},
};
use tracing::debug;

use super::{FileStamps, WatchCoverage, push_unique_target, watch_target};

pub(in crate::config::watch) struct WatchSet {
    queue: Kqueue,
    files: Vec<File>,
    paths: Vec<PathBuf>,
    stamps: FileStamps,
    coverage: WatchCoverage,
}

impl WatchSet {
    pub(in crate::config::watch) fn new(paths: &[PathBuf]) -> nix::Result<Self> {
        let queue = Kqueue::new()?;
        fcntl(&queue, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
        let mut targets = Vec::new();
        let mut complete = true;
        for path in paths {
            for observed in std::iter::once(path.clone()).chain(path.canonicalize().ok()) {
                match watch_target(&observed) {
                    Some(target) => push_unique_target(&mut targets, target),
                    None => complete = false,
                }
            }
        }
        let mut tracked = paths.to_vec();
        let mut requests = Vec::new();
        for target in targets {
            let path = target.directory.join(target.name);
            tracked.push(path.clone());
            requests.push(target.directory);
            if path.is_file() {
                requests.push(path);
            }
        }
        let stamps = FileStamps::read(&tracked);
        let mut files = Vec::new();
        let mut identities = HashSet::new();
        for path in requests {
            match register_path(&queue, &path, &mut identities) {
                Ok(Some(file)) => files.push(file),
                Ok(None) => {}
                Err(error) => {
                    complete = false;
                    debug!(path = %path.display(), %error, "could not watch config path");
                }
            }
        }
        Ok(Self {
            queue,
            files,
            paths: tracked,
            stamps,
            coverage: if complete {
                WatchCoverage::Complete
            } else {
                WatchCoverage::Partial
            },
        })
    }

    pub(in crate::config::watch) fn is_active(&self) -> bool {
        !self.files.is_empty()
    }

    pub(in crate::config::watch) fn coverage(&self) -> WatchCoverage {
        self.coverage
    }

    pub(in crate::config::watch) fn as_fd(&self) -> BorrowedFd<'_> {
        self.queue.as_fd()
    }

    pub(in crate::config::watch) fn drain_relevant(&self) -> bool {
        let empty = vnode_event(0);
        let mut events = [empty; 32];
        let count = match self.queue.kevent(
            &[],
            &mut events,
            Some(nix::libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            }),
        ) {
            Ok(0) => return false,
            Ok(count) => count,
            Err(error) => {
                debug!(%error, "could not drain config filesystem events");
                return true;
            }
        };
        events.iter().take(count).any(|event| {
            event.flags().contains(EvFlags::EV_ERROR)
                || event.fflags().contains(FilterFlag::NOTE_REVOKE)
        }) || FileStamps::read(&self.paths) != self.stamps
    }
}

fn register_path(
    queue: &Kqueue,
    path: &Path,
    identities: &mut HashSet<(u64, u64)>,
) -> std::io::Result<Option<File>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_CLOEXEC | nix::libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    let identity = (metadata.dev(), metadata.ino());
    if identities.contains(&identity) {
        return Ok(None);
    }
    queue.kevent(&[vnode_event(file.as_raw_fd() as usize)], &mut [], None)?;
    identities.insert(identity);
    Ok(Some(file))
}

fn vnode_event(fd: usize) -> KEvent {
    KEvent::new(
        fd,
        EventFilter::EVFILT_VNODE,
        EvFlags::EV_ADD | EvFlags::EV_CLEAR,
        FilterFlag::NOTE_WRITE
            | FilterFlag::NOTE_ATTRIB
            | FilterFlag::NOTE_DELETE
            | FilterFlag::NOTE_RENAME
            | FilterFlag::NOTE_REVOKE,
        0,
        0,
    )
}
