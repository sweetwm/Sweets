use std::{ffi::OsString, os::fd::AsFd, path::PathBuf};

use nix::{
    errno::Errno,
    sys::inotify::{AddWatchFlags, InitFlags, Inotify, WatchDescriptor},
};
use tracing::debug;

use super::{WatchCoverage, push_unique_target, watch_coverage, watch_target};

pub(in crate::config::watch) struct WatchSet {
    inotify: Inotify,
    directories: Vec<WatchDirectory>,
    coverage: WatchCoverage,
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
    pub(in crate::config::watch) fn new(paths: &[PathBuf]) -> nix::Result<Self> {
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

    pub(in crate::config::watch) fn is_active(&self) -> bool {
        !self.directories.is_empty()
    }

    pub(in crate::config::watch) fn coverage(&self) -> WatchCoverage {
        self.coverage
    }

    pub(in crate::config::watch) fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.inotify.as_fd()
    }

    pub(in crate::config::watch) fn drain_relevant(&self) -> bool {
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
