mod targets;

use std::{
    io,
    os::fd::{AsFd, OwnedFd},
    path::PathBuf,
    sync::mpsc::{self, TrySendError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use calloop::channel;
use nix::{
    errno::Errno,
    fcntl::OFlag,
    poll::{PollFd, PollFlags, PollTimeout, poll},
    unistd::{pipe2, write},
};
use tracing::{debug, info, warn};

use self::targets::{FileStamps, WatchSet};

const DEBOUNCE: Duration = Duration::from_millis(100);
const FALLBACK_POLL: Duration = Duration::from_secs(5);
const EVENT_CAPACITY: usize = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ConfigWatchEvent {
    Filesystem,
    PollFallback,
}

pub(crate) struct ConfigWatcher {
    stop: Option<OwnedFd>,
    thread: Option<JoinHandle<()>>,
}

impl ConfigWatcher {
    pub(crate) fn disabled() -> Self {
        Self {
            stop: None,
            thread: None,
        }
    }

    pub(crate) fn start(
        paths: &[PathBuf],
    ) -> io::Result<(Self, channel::Channel<ConfigWatchEvent>)> {
        let (stop_read, stop_write) = pipe2(OFlag::O_CLOEXEC | OFlag::O_NONBLOCK)?;
        let (events, event_rx) = channel::sync_channel(EVENT_CAPACITY);
        let (ready, ready_rx) = mpsc::sync_channel(0);
        let paths = paths.to_vec();
        let thread = thread::Builder::new()
            .name("sweets-config-watch".to_owned())
            .spawn(move || watch_loop(paths, stop_read, events, ready))?;
        ready_rx.recv().map_err(|_| {
            io::Error::other("config watcher stopped before initialization completed")
        })?;
        Ok((
            Self {
                stop: Some(stop_write),
                thread: Some(thread),
            },
            event_rx,
        ))
    }
}

impl Drop for ConfigWatcher {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = write(&stop, &[1]);
        }
        if self
            .thread
            .take()
            .is_some_and(|thread| thread.join().is_err())
        {
            warn!("config watcher stopped after a panic");
        }
    }
}

fn watch_loop(
    paths: Vec<PathBuf>,
    stop: OwnedFd,
    events: channel::SyncSender<ConfigWatchEvent>,
    ready: mpsc::SyncSender<()>,
) {
    let mut stamps = FileStamps::read(&paths);
    let mut watcher = create_watch_set(&paths, true);
    let mut debounce_deadline = None;
    let mut poll_deadline = Instant::now() + FALLBACK_POLL;
    let _ = ready.send(());

    info!(
        paths = paths.len(),
        "watching Lua configuration for hot reload"
    );
    loop {
        let timeout = next_timeout(debounce_deadline, poll_deadline);
        let (stop_ready, watch_ready, watch_fault, poll_failed) =
            poll_sources(&stop, watcher.as_ref(), timeout);
        if stop_ready {
            return;
        }
        if poll_failed {
            thread::sleep(Duration::from_millis(100));
        }

        let now = Instant::now();
        if watch_ready {
            let relevant = watch_fault
                || watcher
                    .as_ref()
                    .is_some_and(|watcher| watcher.drain_relevant());
            if relevant {
                debounce_deadline = Some(now + DEBOUNCE);
                poll_deadline = now + FALLBACK_POLL;
                watcher = create_watch_set(&paths, true);
            }
        }

        if debounce_deadline.is_some_and(|deadline| now >= deadline) {
            debounce_deadline = None;
            stamps = FileStamps::read(&paths);
            send_event(&events, ConfigWatchEvent::Filesystem);
        }

        if now >= poll_deadline {
            let fresh = FileStamps::read(&paths);
            if fresh != stamps {
                stamps = fresh;
                watcher = create_watch_set(&paths, true);
                send_event(&events, ConfigWatchEvent::PollFallback);
            } else if watcher.is_none() {
                watcher = create_watch_set(&paths, false);
            }
            poll_deadline = now + FALLBACK_POLL;
        }
    }
}

fn create_watch_set(paths: &[PathBuf], warn_on_error: bool) -> Option<WatchSet> {
    match WatchSet::new(paths) {
        Ok(watcher) if watcher.is_active() => Some(watcher),
        Ok(_) => {
            debug!("no config directory is currently watchable; using stamp polling");
            None
        }
        Err(error) => {
            if warn_on_error {
                warn!(%error, "config filesystem events unavailable; using stamp polling");
            } else {
                debug!(%error, "config filesystem events remain unavailable");
            }
            None
        }
    }
}

fn poll_sources(
    stop: &OwnedFd,
    watcher: Option<&WatchSet>,
    timeout: Duration,
) -> (bool, bool, bool, bool) {
    let mut descriptors = vec![PollFd::new(stop.as_fd(), PollFlags::POLLIN)];
    if let Some(watcher) = watcher {
        descriptors.push(PollFd::new(
            watcher.as_fd(),
            PollFlags::POLLIN | PollFlags::POLLERR | PollFlags::POLLHUP,
        ));
    }
    let timeout =
        PollTimeout::try_from(timeout.max(Duration::from_millis(1))).unwrap_or(PollTimeout::MAX);
    let failed = match poll(&mut descriptors, timeout) {
        Ok(_) => false,
        Err(Errno::EINTR) => false,
        Err(error) => {
            warn!(%error, "config watcher poll failed");
            true
        }
    };
    let stop_ready = descriptors
        .first()
        .and_then(PollFd::revents)
        .is_some_and(|flags| !flags.is_empty());
    let watch_flags = descriptors.get(1).and_then(PollFd::revents);
    let watch_ready = watch_flags.is_some_and(|flags| !flags.is_empty());
    let watch_fault = watch_flags.is_some_and(|flags| {
        flags.intersects(PollFlags::POLLERR | PollFlags::POLLHUP | PollFlags::POLLNVAL)
    });
    (stop_ready, watch_ready, watch_fault, failed)
}

fn next_timeout(debounce_deadline: Option<Instant>, poll_deadline: Instant) -> Duration {
    let deadline = debounce_deadline
        .map(|debounce| debounce.min(poll_deadline))
        .unwrap_or(poll_deadline);
    deadline.saturating_duration_since(Instant::now())
}

fn send_event(events: &channel::SyncSender<ConfigWatchEvent>, event: ConfigWatchEvent) {
    match events.try_send(event) {
        Ok(()) => debug!(?event, "queued automatic config reload"),
        Err(TrySendError::Full(_)) => debug!(?event, "coalesced automatic config reload"),
        Err(TrySendError::Disconnected(_)) => {}
    }
}

#[cfg(test)]
mod tests {
    use std::{error::Error, fs, process, sync::mpsc, thread, time::SystemTime};

    use super::{ConfigWatchEvent, ConfigWatcher, DEBOUNCE};

    #[test]
    fn save_bursts_emit_one_trailing_debounced_event() -> Result<(), Box<dyn Error>> {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "sweets-hot-reload-worker-{}-{nanos}",
            process::id()
        ));
        fs::create_dir(&directory)?;
        let path = directory.join("sweets.lua");
        fs::write(&path, "initial")?;
        let (watcher, events) = ConfigWatcher::start(std::slice::from_ref(&path))?;

        fs::write(&path, "first")?;
        fs::write(&path, "second")?;
        fs::write(&path, "third")?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let event = loop {
            match events.try_recv() {
                Ok(event) => break event,
                Err(mpsc::TryRecvError::Empty) if std::time::Instant::now() < deadline => {
                    thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(error) => return Err(error.into()),
            }
        };
        assert_eq!(event, ConfigWatchEvent::Filesystem);
        thread::sleep(DEBOUNCE + DEBOUNCE);
        assert!(matches!(events.try_recv(), Err(mpsc::TryRecvError::Empty)));

        drop(watcher);
        fs::remove_dir_all(directory)?;
        Ok(())
    }
}
