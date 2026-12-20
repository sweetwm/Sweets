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

use super::{BindingsContent, ConfigErrorBarContent, ModeIndicatorContent, SwitcherContent};

/// one slot per overlay kind, so a mode-indicator render can never displace a
/// config-error render waiting behind it
const NOTIFY_KINDS: usize = 9;
const REQUEST_CAPACITY: usize = NOTIFY_KINDS;
const RESULT_CAPACITY: usize = NOTIFY_KINDS * 2;

pub(crate) struct NotifyWorker {
    requests: Arc<Mutex<Option<SyncSender<NotifyRequest>>>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone)]
pub(crate) struct NotifyLoader {
    requests: Arc<Mutex<Option<SyncSender<NotifyRequest>>>>,
}

/// one compositor-owned overlay to rasterize off the event loop
pub(crate) enum NotifyRequest {
    ConfigError(ConfigErrorBarRequest),
    ModeIndicator(ModeIndicatorRequest),
    QuitNotice(ModeIndicatorRequest),
    LockNotice(ModeIndicatorRequest),
    Switcher(SwitcherRequest),
    Bindings(BindingsRequest),
    Tabs(super::tabs::TabsRequest),
    Overview(super::overview::NumbersRequest),
    OverviewHints(super::hints::HintsRequest),
}

impl NotifyRequest {
    fn kind(&self) -> usize {
        match self {
            Self::ConfigError(_) => 0,
            Self::ModeIndicator(_) => 1,
            Self::QuitNotice(_) => 2,
            Self::LockNotice(_) => 3,
            Self::Switcher(_) => 4,
            Self::Bindings(_) => 5,
            Self::Tabs(_) => 6,
            Self::Overview(_) => 7,
            Self::OverviewHints(_) => 8,
        }
    }

    fn revision(&self) -> u64 {
        match self {
            Self::ConfigError(request) => request.revision,
            Self::ModeIndicator(request) => request.revision,
            Self::QuitNotice(request) => request.revision,
            Self::LockNotice(request) => request.revision,
            Self::Switcher(request) => request.revision,
            Self::Bindings(request) => request.revision,
            Self::Tabs(request) => request.revision,
            Self::Overview(request) => request.revision,
            Self::OverviewHints(request) => request.revision,
        }
    }
}

pub(crate) enum NotifyResult {
    ConfigError(ConfigErrorBarResult),
    ModeIndicator(ModeIndicatorResult),
    QuitNotice(ModeIndicatorResult),
    LockNotice(ModeIndicatorResult),
    Switcher(SwitcherResult),
    Bindings(BindingsResult),
    Tabs(super::tabs::TabsResult),
    Overview(super::overview::NumbersResult),
    OverviewHints(super::hints::HintsResult),
}

impl NotifyResult {
    fn revision(&self) -> u64 {
        match self {
            Self::ConfigError(result) => result.revision,
            Self::ModeIndicator(result) => result.revision,
            Self::QuitNotice(result) => result.revision,
            Self::LockNotice(result) => result.revision,
            Self::Switcher(result) => result.revision,
            Self::Bindings(result) => result.revision,
            Self::Tabs(result) => result.revision,
            Self::Overview(result) => result.revision,
            Self::OverviewHints(result) => result.revision,
        }
    }
}

pub(crate) struct ConfigErrorBarRequest {
    pub(crate) revision: u64,
    pub(crate) content: ConfigErrorBarContent,
    pub(crate) style: sweets_config::NotifyConfig,
    pub(crate) outputs: Vec<OutputSpec>,
}

pub(crate) struct ModeIndicatorRequest {
    pub(crate) revision: u64,
    pub(crate) content: ModeIndicatorContent,
    pub(crate) style: sweets_config::ModeIndicatorConfig,
    pub(crate) outputs: Vec<IndicatorOutputSpec>,
}

pub(crate) struct SwitcherRequest {
    pub(crate) revision: u64,
    pub(crate) content: SwitcherContent,
    pub(crate) style: sweets_config::RecentWindowsConfig,
    pub(crate) output: OutputSpec,
}

pub(crate) struct BindingsRequest {
    pub(crate) revision: u64,
    pub(crate) content: BindingsContent,
    pub(crate) style: sweets_config::BindingsOverlayConfig,
    pub(crate) output: IndicatorOutputSpec,
}

pub(crate) struct BindingsResult {
    pub(crate) revision: u64,
    pub(crate) panel: Option<RenderedOverlay>,
}

pub(crate) struct SwitcherResult {
    pub(crate) preview: Option<smithay::utils::Rectangle<i32, Logical>>,
    pub(crate) revision: u64,
    pub(crate) panel: Option<RenderedOverlay>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct OutputSpec {
    pub(crate) name: String,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) size: Size<i32, Logical>,
    pub(crate) scale: f64,
}

/// output and the edges occupied by its configuration-error bar
pub(crate) struct IndicatorOutputSpec {
    pub(crate) output: OutputSpec,
    pub(crate) top_inset: i32,
    pub(crate) bottom_inset: i32,
}

impl IndicatorOutputSpec {
    /// leaves at least one logical row when the bar fills a short output
    pub(crate) fn available(self) -> OutputSpec {
        let mut output = self.output;
        let height = output.size.h.max(1);
        let top = self.top_inset.clamp(0, height - 1);
        let bottom = self.bottom_inset.clamp(0, height - top - 1);
        output.location.y += top;
        output.size.h = height - top - bottom;
        output
    }
}

pub(crate) struct ConfigErrorBarResult {
    pub(crate) revision: u64,
    pub(crate) bars: Vec<OutputRaster>,
}

pub(crate) struct ModeIndicatorResult {
    pub(crate) revision: u64,
    pub(crate) indicators: Vec<OutputRaster>,
}

pub(crate) enum OutputRaster {
    Rendered(RenderedOverlay),
    Failed(String),
}

pub(crate) struct RenderedOverlay {
    pub(crate) output_name: String,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) pixel_size: Size<i32, smithay::utils::Buffer>,
    pub(crate) buffer_scale: i32,
    pub(crate) pixels: Vec<u8>,
}

impl NotifyWorker {
    pub(crate) fn start() -> io::Result<(Self, NotifyLoader, channel::Channel<NotifyResult>)> {
        let (requests, request_rx) = mpsc::sync_channel(REQUEST_CAPACITY);
        let requests = Arc::new(Mutex::new(Some(requests)));
        let loader = NotifyLoader {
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

        info!("late runtime teardown phase: stopping notification overlay worker");
        match self.requests.lock() {
            Ok(mut requests) => {
                requests.take();
            }
            Err(poisoned) => {
                poisoned.into_inner().take();
            }
        }
        if thread.join().is_err() {
            warn!("notification overlay worker stopped after a panic");
        }
        info!("late runtime teardown phase complete: stopped notification overlay worker");
    }
}

impl Drop for NotifyWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl NotifyLoader {
    pub(crate) fn request(&self, request: NotifyRequest) -> bool {
        let revision = request.revision();
        let requests = match self.requests.lock() {
            Ok(requests) => requests,
            Err(_) => {
                warn!(revision, "notification worker request state is unavailable");
                return false;
            }
        };
        let Some(requests) = requests.as_ref() else {
            warn!(revision, "notification worker is unavailable");
            return false;
        };
        match requests.try_send(request) {
            Ok(()) => {
                debug!(revision, "queued notification overlay render");
                true
            }
            Err(TrySendError::Full(_)) => {
                debug!(
                    revision,
                    "deferred a notification render behind an older one"
                );
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                warn!(revision, "notification worker is unavailable");
                false
            }
        }
    }
}

fn worker_loop(requests: Receiver<NotifyRequest>, results: channel::SyncSender<NotifyResult>) {
    let mut icons = super::icons::IconResolver::default();
    while let Ok(request) = requests.recv() {
        // coalescing is per kind: the newest request of each kind is rendered
        // and older ones of that kind alone are dropped
        let mut pending: [Option<NotifyRequest>; NOTIFY_KINDS] = std::array::from_fn(|_| None);
        let kind = request.kind();
        pending[kind] = Some(request);
        while let Ok(newer) = requests.try_recv() {
            let kind = newer.kind();
            pending[kind] = Some(newer);
        }
        for request in pending.into_iter().flatten() {
            let result = request.render(&mut icons);
            let revision = result.revision();
            match results.try_send(result) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    debug!(revision, "coalesced a notification overlay render result");
                }
                Err(TrySendError::Disconnected(_)) => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_shutdown_disconnects_a_live_loader() {
        let (worker, loader, _results) =
            NotifyWorker::start().expect("notification worker should start");

        drop(worker);

        assert!(
            !loader.request(NotifyRequest::ConfigError(ConfigErrorBarRequest {
                revision: 1,
                content: ConfigErrorBarContent::apply_error(
                    std::path::Path::new("sweets.lua"),
                    "unused",
                ),
                style: sweets_config::NotifyConfig::default(),
                outputs: Vec::new(),
            }))
        );
    }
}
