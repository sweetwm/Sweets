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

use super::{
    BindingsContent, ConfigErrorBarContent, ModeIndicatorContent, SwitcherContent, render,
};

/// one slot per overlay kind, so a mode-indicator render can never displace a
/// config-error render waiting behind it
const NOTIFY_KINDS: usize = 7;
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
        }
    }

    fn render(self) -> NotifyResult {
        match self {
            Self::Tabs(request) => NotifyResult::Tabs(render::render_tabs(request)),
            Self::ConfigError(request) => NotifyResult::ConfigError(ConfigErrorBarResult {
                revision: request.revision,
                bars: render_each(request.revision, request.outputs, |output| {
                    render::render_bar(&request.content, &request.style, output)
                }),
            }),
            Self::ModeIndicator(request) => NotifyResult::ModeIndicator(ModeIndicatorResult {
                revision: request.revision,
                indicators: render_each(request.revision, request.outputs, |output| {
                    render::render_indicator(&request.content, &request.style, output)
                }),
            }),
            Self::QuitNotice(request) => NotifyResult::QuitNotice(ModeIndicatorResult {
                revision: request.revision,
                indicators: render_each(request.revision, request.outputs, |output| {
                    render::render_quit_notice(&request.content, &request.style, output)
                }),
            }),
            Self::LockNotice(request) => NotifyResult::LockNotice(ModeIndicatorResult {
                revision: request.revision,
                indicators: render_each(request.revision, request.outputs, |output| {
                    render::render_quit_notice(&request.content, &request.style, output)
                }),
            }),
            Self::Switcher(request) => NotifyResult::Switcher(SwitcherResult {
                revision: request.revision,
                panel: match render::render_switcher(
                    &request.content,
                    &request.style,
                    request.output,
                ) {
                    Ok(panel) => Some(panel),
                    Err(error) => {
                        warn!(revision = request.revision, %error, "could not render the switcher");
                        None
                    }
                },
            }),
            Self::Bindings(request) => NotifyResult::Bindings(BindingsResult {
                revision: request.revision,
                panel: match render::render_bindings(
                    &request.content,
                    &request.style,
                    request.output,
                ) {
                    Ok(panel) => Some(panel),
                    Err(error) => {
                        warn!(revision = request.revision, %error, "could not render the bindings overlay");
                        None
                    }
                },
            }),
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
    pub(crate) revision: u64,
    pub(crate) panel: Option<RenderedOverlay>,
}

pub(crate) struct OutputSpec {
    pub(crate) name: String,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) size: Size<i32, Logical>,
    pub(crate) scale: f64,
}

/// an output plus the space a config-error bar already occupies on it, so an
/// overlay is placed below that bar rather than behind it
pub(crate) struct IndicatorOutputSpec {
    pub(crate) output: OutputSpec,
    pub(crate) top_inset: i32,
}

pub(crate) struct ConfigErrorBarResult {
    pub(crate) revision: u64,
    pub(crate) bars: Vec<RenderedOverlay>,
}

pub(crate) struct ModeIndicatorResult {
    pub(crate) revision: u64,
    pub(crate) indicators: Vec<RenderedOverlay>,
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

fn render_each<S>(
    revision: u64,
    outputs: Vec<S>,
    mut render: impl FnMut(S) -> Result<RenderedOverlay, String>,
) -> Vec<RenderedOverlay> {
    outputs
        .into_iter()
        .filter_map(|output| match render(output) {
            Ok(overlay) => Some(overlay),
            Err(error) => {
                warn!(revision, %error, "could not render a notification overlay for an output");
                None
            }
        })
        .collect()
}

fn worker_loop(requests: Receiver<NotifyRequest>, results: channel::SyncSender<NotifyResult>) {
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
            let result = request.render();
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
