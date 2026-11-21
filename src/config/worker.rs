use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
};

use calloop::channel;
use tracing::{debug, info, warn};

use super::ReloadCandidate;

const REQUEST_CAPACITY: usize = 1;
const RESULT_CAPACITY: usize = 1;

pub(crate) struct ReloadWorker {
    requests: Option<SyncSender<()>>,
    latest_requested: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl ReloadWorker {
    pub(crate) fn start(
        backend: sweets_config::ConfigBackend,
    ) -> io::Result<(Self, channel::Channel<ReloadResult>)> {
        let (requests, request_rx) = mpsc::sync_channel(REQUEST_CAPACITY);
        let (results, result_rx) = channel::sync_channel(RESULT_CAPACITY);
        let latest_requested = Arc::new(AtomicU64::new(0));
        let worker_latest = Arc::clone(&latest_requested);
        let thread = thread::Builder::new()
            .name("sweets-config".to_owned())
            .spawn(move || worker_loop(request_rx, worker_latest, results, backend))?;
        Ok((
            Self {
                requests: Some(requests),
                latest_requested,
                thread: Some(thread),
            },
            result_rx,
        ))
    }

    pub(crate) fn request(&self, generation: u64) {
        self.latest_requested.store(generation, Ordering::Release);
        let Some(requests) = &self.requests else {
            warn!(generation, "config worker is unavailable");
            return;
        };
        match requests.try_send(()) {
            Ok(()) => debug!(generation, "queued config reload"),
            Err(TrySendError::Full(())) => {
                debug!(generation, "coalesced config reload request");
            }
            Err(TrySendError::Disconnected(())) => {
                warn!(generation, "config worker disconnected");
            }
        }
    }

    pub(crate) fn shutdown(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };

        info!("late runtime teardown phase: stopping config reload worker");
        self.requests.take();
        if thread.join().is_err() {
            warn!("config worker stopped after a panic");
        }
        info!("late runtime teardown phase complete: stopped config reload worker");
    }
}

impl Drop for ReloadWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub(crate) struct ReloadResult {
    pub(super) generation: u64,
    pub(super) outcome: Result<ReloadCandidate, sweets_config::ConfigError>,
    pub(super) watch_paths: Vec<std::path::PathBuf>,
    pub(super) retry_paths: Vec<std::path::PathBuf>,
    pub(super) source_graph: sweets_config::ConfigSourceGraph,
}

impl ReloadResult {
    #[cfg(test)]
    pub(super) fn success(generation: u64, candidate: ReloadCandidate) -> Self {
        Self {
            generation,
            outcome: Ok(candidate),
            watch_paths: Vec::new(),
            retry_paths: Vec::new(),
            source_graph: sweets_config::ConfigSourceGraph::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn failure(
        generation: u64,
        error: sweets_config::ConfigError,
        watch_paths: Vec<std::path::PathBuf>,
        retry_paths: Vec<std::path::PathBuf>,
    ) -> Self {
        Self {
            generation,
            outcome: Err(error),
            watch_paths,
            retry_paths,
            source_graph: sweets_config::ConfigSourceGraph::default(),
        }
    }
}

fn worker_loop(
    requests: Receiver<()>,
    latest_requested: Arc<AtomicU64>,
    results: channel::SyncSender<ReloadResult>,
    backend: sweets_config::ConfigBackend,
) {
    while requests.recv().is_ok() {
        let mut generation = latest_requested.load(Ordering::Acquire);
        loop {
            let (outcome, watch_paths, retry_paths, source_graph) = load_candidate(backend);
            let result = ReloadResult {
                generation,
                outcome,
                watch_paths,
                retry_paths,
                source_graph,
            };
            match results.try_send(result) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    debug!(generation, "coalesced config reload result");
                }
                Err(TrySendError::Disconnected(_)) => return,
            }

            drain_requests(&requests);
            let next = latest_requested.load(Ordering::Acquire);
            if next == generation {
                break;
            }
            generation = next;
        }
    }
}

fn drain_requests(requests: &Receiver<()>) {
    while let Ok(()) = requests.try_recv() {}
}

fn load_candidate(
    backend: sweets_config::ConfigBackend,
) -> (
    Result<ReloadCandidate, sweets_config::ConfigError>,
    Vec<std::path::PathBuf>,
    Vec<std::path::PathBuf>,
    sweets_config::ConfigSourceGraph,
) {
    let attempt = match sweets_config::load_user_attempt_for(backend) {
        Ok(attempt) => attempt,
        Err(error) => {
            return (
                Err(error),
                Vec::new(),
                Vec::new(),
                sweets_config::ConfigSourceGraph::default(),
            );
        }
    };
    let mut watch_paths = attempt.watch_paths().to_vec();
    let retry_paths = attempt.source_graph().retry_paths();
    let source_graph = attempt.source_graph().clone();
    let outcome = attempt.into_result().and_then(|loaded| {
        let path = loaded.path().to_path_buf();
        let origin = loaded.origin();
        let candidate_sources = loaded.source_graph().clone();
        let settings = loaded.settings_metadata().clone();
        let config = loaded.into_config();
        let artwork = super::artwork::load(&config, &path, &mut watch_paths)?;
        Ok(ReloadCandidate {
            path,
            origin,
            config,
            settings,
            artwork,
            watch_paths: watch_paths.clone(),
            source_graph: candidate_sources,
        })
    });
    (outcome, watch_paths, retry_paths, source_graph)
}
