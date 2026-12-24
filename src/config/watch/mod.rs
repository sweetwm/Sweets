mod targets;

use std::{
    io,
    os::fd::{AsFd, OwnedFd},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use calloop::channel;
use nix::{
    errno::Errno,
    fcntl::OFlag,
    poll::{PollFd, PollFlags, PollTimeout, poll},
    unistd::{pipe2, read, write},
};
use tracing::{debug, info, warn};

use sweets_config::ConfigSourceGraph;

use self::targets::{FileStamps, WatchCoverage, WatchSet};

const DEBOUNCE: Duration = Duration::from_millis(100);
const DEGRADED_FALLBACK_POLL: Duration = Duration::from_secs(5);
const COMPLETE_FALLBACK_POLL: Duration = Duration::from_secs(30);
const EVENT_CAPACITY: usize = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ConfigWatchEvent {
    Filesystem,
    PollFallback,
}

pub(crate) struct ConfigWatcher {
    wake: Option<OwnedFd>,
    stopped: Arc<AtomicBool>,
    targets: Arc<Mutex<WatchTargets>>,
    status: Arc<WatchStatus>,
    thread: Option<JoinHandle<()>>,
}

struct WatchStatus {
    revision: AtomicU64,
    published: Mutex<(u64, Option<WatchCoverage>)>,
}

impl WatchStatus {
    fn new() -> Self {
        Self {
            revision: AtomicU64::new(0),
            published: Mutex::new((0, None)),
        }
    }

    fn publish(&self, revision: u64, watcher: Option<&WatchSet>) {
        *self
            .published
            .lock()
            .unwrap_or_else(|error| error.into_inner()) =
            (revision, watcher.map(WatchSet::coverage));
    }
}

#[derive(Clone, Eq, PartialEq)]
struct WatchTargets {
    paths: Vec<PathBuf>,
    retry_paths: Vec<PathBuf>,
    source_graph: ConfigSourceGraph,
}

impl ConfigWatcher {
    pub(crate) fn disabled() -> Self {
        Self {
            wake: None,
            stopped: Arc::new(AtomicBool::new(true)),
            targets: Arc::new(Mutex::new(WatchTargets {
                paths: Vec::new(),
                retry_paths: Vec::new(),
                source_graph: ConfigSourceGraph::default(),
            })),
            status: Arc::new(WatchStatus::new()),
            thread: None,
        }
    }

    pub(crate) fn start(
        paths: &[PathBuf],
        retry_paths: &[PathBuf],
        source_graph: &ConfigSourceGraph,
    ) -> io::Result<(Self, channel::Channel<ConfigWatchEvent>)> {
        let (stop_read, stop_write) = pipe2(OFlag::O_CLOEXEC | OFlag::O_NONBLOCK)?;
        let (events, event_rx) = channel::sync_channel(EVENT_CAPACITY);
        let (ready, ready_rx) = mpsc::sync_channel(0);
        let targets = Arc::new(Mutex::new(WatchTargets {
            paths: paths.to_vec(),
            retry_paths: retry_paths.to_vec(),
            source_graph: source_graph.clone(),
        }));
        let stopped = Arc::new(AtomicBool::new(false));
        let status = Arc::new(WatchStatus::new());
        let worker_targets = Arc::clone(&targets);
        let worker_stopped = Arc::clone(&stopped);
        let worker_status = Arc::clone(&status);
        let thread = thread::Builder::new()
            .name("sweets-config-watch".to_owned())
            .spawn(move || {
                watch_loop(
                    worker_targets,
                    Arc::clone(&worker_stopped),
                    worker_status,
                    stop_read,
                    events,
                    ready,
                );
                worker_stopped.store(true, Ordering::Release);
            })?;
        ready_rx.recv().map_err(|_| {
            io::Error::other("config watcher stopped before initialization completed")
        })?;
        Ok((
            Self {
                wake: Some(stop_write),
                stopped,
                targets,
                status,
                thread: Some(thread),
            },
            event_rx,
        ))
    }

    pub(crate) fn ipc_snapshot(&self) -> sweets_ipc::ConfigWatchSnapshot {
        use sweets_ipc::{ConfigWatchCoverage as Coverage, ConfigWatchSnapshot};
        if self.wake.is_none() || self.stopped.load(Ordering::Acquire) {
            return ConfigWatchSnapshot {
                coverage: Coverage::Disabled,
                poll_interval_seconds: None,
            };
        }
        let requested = self.status.revision.load(Ordering::Acquire);
        let (published, coverage) = *self
            .status
            .published
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if requested != published {
            return ConfigWatchSnapshot {
                coverage: Coverage::Updating,
                poll_interval_seconds: None,
            };
        }
        ConfigWatchSnapshot {
            coverage: match coverage {
                Some(WatchCoverage::Complete) => Coverage::Complete,
                Some(WatchCoverage::Partial) => Coverage::Partial,
                None => Coverage::Unavailable,
            },
            poll_interval_seconds: Some(fallback_poll_interval_for(coverage).as_secs() as u16),
        }
    }

    pub(crate) fn replace_paths(
        &self,
        paths: Vec<PathBuf>,
        retry_paths: Vec<PathBuf>,
        source_graph: &ConfigSourceGraph,
    ) {
        if self.wake.is_none() {
            return;
        }
        let next = WatchTargets {
            paths,
            retry_paths,
            source_graph: source_graph.clone(),
        };
        let mut targets = self
            .targets
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if *targets == next {
            return;
        }
        *targets = next;
        drop(targets);
        self.status.revision.fetch_add(1, Ordering::Release);
        if let Some(wake) = &self.wake {
            let _ = write(wake, &[1]);
        }
    }

    pub(crate) fn shutdown(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };

        info!("late runtime teardown phase: stopping config watcher");
        self.stopped.store(true, Ordering::Release);
        if let Some(wake) = self.wake.take() {
            let _ = write(&wake, &[1]);
        }
        if thread.join().is_err() {
            warn!("config watcher stopped after a panic");
        }
        info!("late runtime teardown phase complete: stopped config watcher");
    }
}

impl Drop for ConfigWatcher {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn watch_loop(
    shared_targets: Arc<Mutex<WatchTargets>>,
    stopped: Arc<AtomicBool>,
    status: Arc<WatchStatus>,
    wake: OwnedFd,
    events: channel::SyncSender<ConfigWatchEvent>,
    ready: mpsc::SyncSender<()>,
) {
    let mut targets = shared_targets
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let mut active_revision = status.revision.load(Ordering::Acquire);
    let mut stamps = FileStamps::read(&targets.paths);
    let mut watcher = create_watch_set(&targets.paths, true);
    let mut debounce_deadline = None;
    let mut poll_deadline = Instant::now() + fallback_poll_interval(watcher.as_ref());
    retry_if_sources_changed(&targets, &events);
    status.publish(active_revision, watcher.as_ref());
    let _ = ready.send(());

    info!(
        paths = targets.paths.len(),
        coverage = watch_coverage_name(watcher.as_ref()),
        fallback_poll_seconds = fallback_poll_interval(watcher.as_ref()).as_secs(),
        "watching Lua configuration for hot reload"
    );
    loop {
        let timeout = next_timeout(debounce_deadline, poll_deadline);
        let (wake_ready, watch_ready, watch_fault, poll_failed) =
            poll_sources(&wake, watcher.as_ref(), timeout);
        if wake_ready {
            drain_wake(&wake);
            if stopped.load(Ordering::Acquire) {
                return;
            }
            let next_revision = status.revision.load(Ordering::Acquire);
            if next_revision != active_revision {
                active_revision = next_revision;
                let next = shared_targets
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone();
                if next.paths != targets.paths || next.retry_paths != targets.retry_paths {
                    stamps = FileStamps::read(&next.paths);
                    watcher = create_watch_set(&next.paths, true);
                    debounce_deadline = None;
                    poll_deadline = Instant::now() + fallback_poll_interval(watcher.as_ref());
                    info!(
                        paths = next.paths.len(),
                        coverage = watch_coverage_name(watcher.as_ref()),
                        fallback_poll_seconds = fallback_poll_interval(watcher.as_ref()).as_secs(),
                        "updated Lua configuration source watches"
                    );
                }
                targets = next;
                retry_if_sources_changed(&targets, &events);
                status.publish(active_revision, watcher.as_ref());
            }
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
                watcher = create_watch_set(&targets.paths, true);
                status.publish(active_revision, watcher.as_ref());
                poll_deadline = now + fallback_poll_interval(watcher.as_ref());
            }
        }

        if debounce_deadline.is_some_and(|deadline| now >= deadline) {
            debounce_deadline = None;
            stamps = FileStamps::read(&targets.paths);
            send_event(&events, ConfigWatchEvent::Filesystem);
        }

        if now >= poll_deadline {
            let fresh = FileStamps::read(&targets.paths);
            if fresh != stamps {
                stamps = fresh;
                watcher = create_watch_set(&targets.paths, true);
                send_event(&events, ConfigWatchEvent::PollFallback);
            } else if watcher
                .as_ref()
                .is_none_or(|watcher| watcher.coverage() == WatchCoverage::Partial)
            {
                watcher = create_watch_set(&targets.paths, false);
            }
            status.publish(active_revision, watcher.as_ref());
            poll_deadline = now + fallback_poll_interval(watcher.as_ref());
        }
    }
}

fn fallback_poll_interval(watcher: Option<&WatchSet>) -> Duration {
    fallback_poll_interval_for(watcher.map(WatchSet::coverage))
}

fn fallback_poll_interval_for(coverage: Option<WatchCoverage>) -> Duration {
    match coverage {
        Some(WatchCoverage::Complete) => COMPLETE_FALLBACK_POLL,
        Some(WatchCoverage::Partial) | None => DEGRADED_FALLBACK_POLL,
    }
}

fn watch_coverage_name(watcher: Option<&WatchSet>) -> &'static str {
    match watcher.map(WatchSet::coverage) {
        Some(WatchCoverage::Complete) => "complete",
        Some(WatchCoverage::Partial) => "partial",
        None => "unavailable",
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
    wake: &OwnedFd,
    watcher: Option<&WatchSet>,
    timeout: Duration,
) -> (bool, bool, bool, bool) {
    let timeout =
        PollTimeout::try_from(timeout.max(Duration::from_millis(1))).unwrap_or(PollTimeout::MAX);
    let wake_descriptor = PollFd::new(wake.as_fd(), PollFlags::POLLIN);
    let Some(watcher) = watcher else {
        let mut descriptors = [wake_descriptor];
        let failed = poll_descriptors(&mut descriptors, timeout);
        let wake_ready = descriptor_ready(&descriptors[0]);
        return (wake_ready, false, false, failed);
    };
    let watch_descriptor = PollFd::new(
        watcher.as_fd(),
        PollFlags::POLLIN | PollFlags::POLLERR | PollFlags::POLLHUP,
    );
    let mut descriptors = [wake_descriptor, watch_descriptor];
    let failed = poll_descriptors(&mut descriptors, timeout);
    let wake_ready = descriptor_ready(&descriptors[0]);
    let watch_flags = descriptors[1].revents();
    let watch_ready = watch_flags.is_some_and(|flags| !flags.is_empty());
    let watch_fault = watch_flags.is_some_and(|flags| {
        flags.intersects(PollFlags::POLLERR | PollFlags::POLLHUP | PollFlags::POLLNVAL)
    });
    (wake_ready, watch_ready, watch_fault, failed)
}

fn poll_descriptors(descriptors: &mut [PollFd<'_>], timeout: PollTimeout) -> bool {
    match poll(descriptors, timeout) {
        Ok(_) => false,
        Err(Errno::EINTR) => false,
        Err(error) => {
            warn!(%error, "config watcher poll failed");
            true
        }
    }
}

fn descriptor_ready(descriptor: &PollFd<'_>) -> bool {
    descriptor.revents().is_some_and(|flags| !flags.is_empty())
}

fn drain_wake(wake: &OwnedFd) {
    let mut buffer = [0_u8; 64];
    loop {
        match read(wake, &mut buffer) {
            Ok(0) | Err(Errno::EAGAIN) => return,
            Ok(_) => {}
            Err(error) => {
                debug!(%error, "could not drain config watcher wake pipe");
                return;
            }
        }
    }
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

fn retry_if_sources_changed(
    targets: &WatchTargets,
    events: &channel::SyncSender<ConfigWatchEvent>,
) {
    // The watcher must already be listening when we compare the evaluated sources.
    if let Err(error) = targets.source_graph.verify_unchanged() {
        debug!(%error, "configuration changed before source watches were ready");
        send_event(events, ConfigWatchEvent::Filesystem);
    } else if targets
        .retry_paths
        .iter()
        .any(|path| std::fs::metadata(path).is_ok())
    {
        send_event(events, ConfigWatchEvent::Filesystem);
    }
}

#[cfg(test)]
mod tests {
    use std::{error::Error, fs, process, sync::mpsc, thread, time::SystemTime};

    use sweets_config::{ConfigSourceGraph, load_explicit_attempt};

    use super::{
        COMPLETE_FALLBACK_POLL, ConfigWatchEvent, ConfigWatcher, DEBOUNCE, DEGRADED_FALLBACK_POLL,
        fallback_poll_interval, fallback_poll_interval_for,
    };
    use crate::config::watch::targets::{WatchCoverage, WatchSet};

    #[test]
    fn fallback_poll_is_slow_only_with_complete_watch_coverage() -> Result<(), Box<dyn Error>> {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "sweets-hot-reload-coverage-{}-{nanos}",
            process::id()
        ));
        fs::create_dir(&directory)?;
        let path = directory.join("sweets.lua");
        fs::write(&path, "config")?;
        let watcher = WatchSet::new(std::slice::from_ref(&path))?;

        assert_eq!(watcher.coverage(), WatchCoverage::Complete);
        assert_eq!(
            fallback_poll_interval(Some(&watcher)),
            COMPLETE_FALLBACK_POLL
        );
        assert_eq!(
            fallback_poll_interval_for(Some(WatchCoverage::Partial)),
            DEGRADED_FALLBACK_POLL
        );
        assert_eq!(fallback_poll_interval(None), DEGRADED_FALLBACK_POLL);

        fs::remove_dir_all(directory)?;
        Ok(())
    }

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
        let (watcher, events) = ConfigWatcher::start(
            std::slice::from_ref(&path),
            &[],
            &ConfigSourceGraph::default(),
        )?;

        fs::write(&path, "first")?;
        fs::write(&path, "second")?;
        fs::write(&path, "third")?;

        // keep the one-slot channel occupied until the complete write burst has
        // had a quiet window. An oversubscribed runner may otherwise pause this
        // thread between writes for longer than the debounce and let the test
        // consume an early event, incorrectly turning the remaining writes into
        // a second expected notification.
        thread::sleep(DEBOUNCE + DEBOUNCE);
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

    #[test]
    fn replacement_graph_retries_a_leaf_created_before_install() -> Result<(), Box<dyn Error>> {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("sweets-hot-reload-graph-{}-{nanos}", process::id()));
        fs::create_dir(&directory)?;
        let root = directory.join("sweets.lua");
        let leaf = directory.join("rules.lua");
        fs::write(&root, "sweets.include(\"rules.lua\")")?;
        let graph = ConfigSourceGraph::default();
        let (watcher, events) = ConfigWatcher::start(std::slice::from_ref(&root), &[], &graph)?;

        fs::write(
            &leaf,
            "sweets.window_rule({ app_id = \"foot\", workspace = 2 })",
        )?;
        watcher.replace_paths(vec![root, leaf.clone()], vec![leaf], &graph);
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

        drop(watcher);
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn startup_watch_retries_an_include_replaced_after_evaluation() -> Result<(), Box<dyn Error>> {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("sweets-hot-reload-start-{}-{nanos}", process::id()));
        fs::create_dir(&directory)?;
        let root = directory.join("sweets.lua");
        let leaf = directory.join("rules.lua");
        fs::write(&root, "sweets.include('rules.lua')")?;
        fs::write(&leaf, "sweets.border({ width = 5 })")?;
        let loaded = load_explicit_attempt(&root)?.into_result()?;

        let replacement = directory.join("rules.next");
        fs::write(&replacement, "sweets.border({ width = 9 })")?;
        fs::rename(replacement, leaf)?;
        let (watcher, events) =
            ConfigWatcher::start(loaded.watch_paths(), &[], loaded.source_graph())?;
        let event = events.try_recv();

        drop(watcher);
        fs::remove_dir_all(directory)?;
        assert_eq!(event?, ConfigWatchEvent::Filesystem);
        Ok(())
    }
}
