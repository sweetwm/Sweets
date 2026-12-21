use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
};

use calloop::channel;
use tracing::{debug, info, warn};

use super::{
    asset::{CursorAsset, CursorCacheKey},
    decoder::decode,
};

const REQUEST_CAPACITY: usize = 64;
const RESULT_CAPACITY: usize = 64;

pub(crate) struct CursorWorker {
    requests: Arc<Mutex<Option<SyncSender<CursorLoadRequest>>>>,
    stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone)]
pub(crate) struct CursorLoader {
    requests: Arc<Mutex<Option<SyncSender<CursorLoadRequest>>>>,
    outstanding: Arc<AtomicUsize>,
}

pub(crate) struct CursorLoadResult {
    pub(super) generation: u64,
    pub(super) key: CursorCacheKey,
    pub(super) outcome: CursorLoadOutcome,
    _slot: ResultSlot,
}

pub(super) enum CursorLoadOutcome {
    Loaded(CursorAsset),
    Missing,
    Rejected(String),
}

struct CursorLoadRequest {
    generation: u64,
    theme: Arc<str>,
    size: u16,
    key: CursorCacheKey,
    slot: ResultSlot,
}

// Every admitted job reserves room until its completion is consumed or dropped.
struct ResultSlot(Arc<AtomicUsize>);

impl Drop for ResultSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl CursorWorker {
    pub(crate) fn start() -> io::Result<(Self, CursorLoader, channel::Channel<CursorLoadResult>)> {
        let (requests, request_rx) = mpsc::sync_channel(REQUEST_CAPACITY);
        let requests = Arc::new(Mutex::new(Some(requests)));
        let loader = CursorLoader {
            requests: Arc::clone(&requests),
            outstanding: Arc::new(AtomicUsize::new(0)),
        };
        let (results, result_rx) = channel::sync_channel(RESULT_CAPACITY);
        let stopped = Arc::new(AtomicBool::new(false));
        let worker_stopped = Arc::clone(&stopped);
        let thread = thread::Builder::new()
            .name("sweets-cursor".to_owned())
            .spawn(move || worker_loop(request_rx, results, worker_stopped))?;
        Ok((
            Self {
                requests,
                stopped,
                thread: Some(thread),
            },
            loader,
            result_rx,
        ))
    }

    pub(crate) fn shutdown(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };

        info!("late runtime teardown phase: stopping cursor worker");
        self.stopped.store(true, Ordering::Release);
        match self.requests.lock() {
            Ok(mut requests) => {
                requests.take();
            }
            Err(poisoned) => {
                poisoned.into_inner().take();
            }
        }
        if thread.join().is_err() {
            warn!("cursor worker stopped after a panic");
        }
        info!("late runtime teardown phase complete: stopped cursor worker");
    }
}

impl Drop for CursorWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl CursorLoader {
    pub(super) fn request(
        &self,
        generation: u64,
        theme: Arc<str>,
        size: u16,
        key: CursorCacheKey,
    ) -> bool {
        let requests = match self.requests.lock() {
            Ok(requests) => requests,
            Err(_) => {
                warn!("cursor worker request state is unavailable");
                return false;
            }
        };
        let Some(requests) = requests.as_ref() else {
            warn!("cursor worker is unavailable");
            return false;
        };
        // The sender lock serializes reservations, and dropping a slot only lowers the count.
        if self.outstanding.load(Ordering::Relaxed) >= RESULT_CAPACITY {
            debug!("deferred cursor load until a result slot is available");
            return false;
        }
        self.outstanding.fetch_add(1, Ordering::Relaxed);
        let request = CursorLoadRequest {
            generation,
            theme,
            size,
            key,
            slot: ResultSlot(Arc::clone(&self.outstanding)),
        };
        match requests.try_send(request) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                warn!("cursor request queue reached its bounded capacity");
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                warn!("cursor worker is unavailable");
                false
            }
        }
    }
}

fn worker_loop(
    requests: Receiver<CursorLoadRequest>,
    results: channel::SyncSender<CursorLoadResult>,
    stopped: Arc<AtomicBool>,
) {
    while let Ok(request) = requests.recv() {
        if stopped.load(Ordering::Acquire) {
            return;
        }
        let outcome = load_cursor(&request);
        let result = CursorLoadResult {
            generation: request.generation,
            key: request.key,
            outcome,
            _slot: request.slot,
        };
        if stopped.load(Ordering::Acquire) {
            return;
        }
        match results.try_send(result) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                warn!("cursor result queue reached its bounded capacity");
            }
            Err(TrySendError::Disconnected(_)) => return,
        }
    }
}

fn load_cursor(request: &CursorLoadRequest) -> CursorLoadOutcome {
    let theme = xcursor::CursorTheme::load(&request.theme);
    let path = std::iter::once(request.key.icon.name())
        .chain(request.key.icon.alt_names().iter().copied())
        .find_map(|name| theme.load_icon(name));
    let Some(path) = path else {
        return CursorLoadOutcome::Missing;
    };
    match decode(
        &path,
        request
            .key
            .requested_size
            .map(u32::from)
            .unwrap_or_else(|| u32::from(request.size) * request.key.scale as u32),
        request.key.scale,
    ) {
        Ok(asset) => CursorLoadOutcome::Loaded(asset),
        Err(error) => CursorLoadOutcome::Rejected(error),
    }
}

#[cfg(test)]
mod tests {
    use smithay::input::pointer::CursorIcon;

    use super::*;

    #[test]
    fn worker_shutdown_disconnects_a_live_loader() {
        let (mut worker, loader, _results) =
            CursorWorker::start().expect("cursor worker should start");

        worker.shutdown();

        assert!(!loader.request(
            1,
            Arc::from("default"),
            24,
            CursorCacheKey {
                icon: CursorIcon::Default,
                scale: 1,
                requested_size: None,
            },
        ));
    }
}
