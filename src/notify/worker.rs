use std::{
    io,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
};

use calloop::channel;
use smithay::utils::{Logical, Point, Size};
use tracing::{debug, info, warn};

use super::{ConfigErrorBarContent, render};

const REQUEST_CAPACITY: usize = 1;
const RESULT_CAPACITY: usize = 1;

pub(crate) struct ConfigErrorBarWorker {
    requests: Arc<Mutex<Option<SyncSender<ConfigErrorBarRequest>>>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone)]
pub(crate) struct ConfigErrorBarLoader {
    requests: Arc<Mutex<Option<SyncSender<ConfigErrorBarRequest>>>>,
}

pub(crate) struct ConfigErrorBarRequest {
    pub(crate) revision: u64,
    pub(crate) content: ConfigErrorBarContent,
    pub(crate) style: sweets_config::NotifyConfig,
    pub(crate) outputs: Vec<OutputSpec>,
}

pub(crate) struct OutputSpec {
    pub(crate) name: String,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) size: Size<i32, Logical>,
    pub(crate) scale: f64,
}

pub(crate) struct ConfigErrorBarResult {
    pub(crate) revision: u64,
    pub(crate) bars: Vec<RenderedBar>,
}

pub(crate) struct RenderedBar {
    pub(crate) output_name: String,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) pixel_size: Size<i32, smithay::utils::Buffer>,
    pub(crate) buffer_scale: i32,
    pub(crate) pixels: Vec<u8>,
}

impl ConfigErrorBarWorker {
    pub(crate) fn start() -> io::Result<(
        Self,
        ConfigErrorBarLoader,
        channel::Channel<ConfigErrorBarResult>,
    )> {
        let (requests, request_rx) = mpsc::sync_channel(REQUEST_CAPACITY);
        let requests = Arc::new(Mutex::new(Some(requests)));
        let loader = ConfigErrorBarLoader {
            requests: Arc::clone(&requests),
        };
        let (results, result_rx) = channel::sync_channel(RESULT_CAPACITY);
        let thread = thread::Builder::new()
            .name("sweets-notify".to_owned())
            .spawn(move || worker_loop(request_rx, results))?;
        Ok((
            Self {
                requests,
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

        info!("late runtime teardown phase: stopping config-error bar worker");
        match self.requests.lock() {
            Ok(mut requests) => {
                requests.take();
            }
            Err(poisoned) => {
                poisoned.into_inner().take();
            }
        }
        if thread.join().is_err() {
            warn!("config-error bar worker stopped after a panic");
        }
        info!("late runtime teardown phase complete: stopped config-error bar worker");
    }
}

impl Drop for ConfigErrorBarWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl ConfigErrorBarLoader {
    pub(crate) fn request(&self, request: ConfigErrorBarRequest) -> bool {
        let revision = request.revision;
        let requests = match self.requests.lock() {
            Ok(requests) => requests,
            Err(_) => {
                warn!(
                    revision,
                    "config-error bar worker request state is unavailable"
                );
                return false;
            }
        };
        let Some(requests) = requests.as_ref() else {
            warn!(revision, "config-error bar worker is unavailable");
            return false;
        };
        match requests.try_send(request) {
            Ok(()) => {
                debug!(revision, "queued config-error bar render");
                true
            }
            Err(TrySendError::Full(_)) => {
                debug!(
                    revision,
                    "deferred config-error bar render behind an older request"
                );
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                warn!(revision, "config-error bar worker is unavailable");
                false
            }
        }
    }
}

fn worker_loop(
    requests: Receiver<ConfigErrorBarRequest>,
    results: channel::SyncSender<ConfigErrorBarResult>,
) {
    while let Ok(mut request) = requests.recv() {
        while let Ok(newer) = requests.try_recv() {
            request = newer;
        }
        let revision = request.revision;
        let bars = request
            .outputs
            .into_iter()
            .filter_map(|output| {
                match render::render_bar(&request.content, &request.style, output) {
                    Ok(bar) => Some(bar),
                    Err(error) => {
                        warn!(revision, %error, "could not render config-error bar for an output");
                        None
                    }
                }
            })
            .collect();
        match results.try_send(ConfigErrorBarResult { revision, bars }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                debug!(revision, "coalesced config-error bar render result");
            }
            Err(TrySendError::Disconnected(_)) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_shutdown_disconnects_a_live_loader() {
        let (worker, loader, _results) =
            ConfigErrorBarWorker::start().expect("config-error worker should start");

        drop(worker);

        assert!(!loader.request(ConfigErrorBarRequest {
            revision: 1,
            content: ConfigErrorBarContent::apply_error(
                std::path::Path::new("sweets.lua"),
                "unused",
            ),
            style: sweets_config::NotifyConfig::default(),
            outputs: Vec::new(),
        }));
    }
}
