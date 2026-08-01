use std::{
    io,
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
};

use calloop::channel;
use tracing::warn;

use super::{
    asset::{CursorAsset, CursorCacheKey},
    decoder::decode,
};

const REQUEST_CAPACITY: usize = 64;
const RESULT_CAPACITY: usize = 64;

pub(crate) struct CursorWorker {
    requests: Option<SyncSender<CursorLoadRequest>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone)]
pub(crate) struct CursorLoader {
    requests: SyncSender<CursorLoadRequest>,
}

pub(crate) struct CursorLoadResult {
    pub(super) generation: u64,
    pub(super) key: CursorCacheKey,
    pub(super) outcome: CursorLoadOutcome,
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
}

impl CursorWorker {
    pub(crate) fn start() -> io::Result<(Self, CursorLoader, channel::Channel<CursorLoadResult>)> {
        let (requests, request_rx) = mpsc::sync_channel(REQUEST_CAPACITY);
        let loader = CursorLoader {
            requests: requests.clone(),
        };
        let (results, result_rx) = channel::sync_channel(RESULT_CAPACITY);
        let thread = thread::Builder::new()
            .name("sweets-cursor".to_owned())
            .spawn(move || worker_loop(request_rx, results))?;
        Ok((
            Self {
                requests: Some(requests),
                thread: Some(thread),
            },
            loader,
            result_rx,
        ))
    }
}

impl Drop for CursorWorker {
    fn drop(&mut self) {
        self.requests.take();
        if self
            .thread
            .take()
            .is_some_and(|thread| thread.join().is_err())
        {
            warn!("cursor worker stopped after a panic");
        }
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
        let request = CursorLoadRequest {
            generation,
            theme,
            size,
            key,
        };
        match self.requests.try_send(request) {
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
) {
    while let Ok(request) = requests.recv() {
        let result = CursorLoadResult {
            generation: request.generation,
            key: request.key,
            outcome: load_cursor(&request),
        };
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
