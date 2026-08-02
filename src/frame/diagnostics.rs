use std::time::{Duration, Instant};

use smithay::reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface};
use tracing::info;

const REPORT_INTERVAL: Duration = Duration::from_secs(5);
const MAX_SOURCES: usize = 32;
const TOP_SOURCES: usize = 5;

#[derive(Clone, Copy)]
pub(crate) enum FrameCycleKind {
    Submitted,
    Estimated,
}

#[derive(Default)]
struct SourceCounters {
    source: String,
    commits: u64,
    callback_requests: u64,
    callbacks_sent: u64,
    redraw_commits: u64,
}

pub(crate) struct FrameDiagnostics {
    enabled: bool,
    interval_started: Instant,
    sources: Vec<SourceCounters>,
    other_commits: u64,
    other_callback_requests: u64,
    other_callbacks_sent: u64,
    submitted_cycles: u64,
    estimated_cycles: u64,
}

impl FrameDiagnostics {
    pub(crate) fn new() -> Self {
        let enabled = std::env::var_os("SWEETS_PROFILE_RENDER")
            .and_then(|value| value.into_string().ok())
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        if enabled {
            info!(
                max_sources = MAX_SOURCES,
                "frame callback and commit attribution enabled"
            );
        }
        Self {
            enabled,
            interval_started: Instant::now(),
            sources: Vec::new(),
            other_commits: 0,
            other_callback_requests: 0,
            other_callbacks_sent: 0,
            submitted_cycles: 0,
            estimated_cycles: 0,
        }
    }

    pub(crate) fn record_commit(
        &mut self,
        surface: &WlSurface,
        callback_requests: u64,
        redraw: bool,
    ) {
        if !self.enabled {
            return;
        }
        if let Some(source) = self.source_mut(surface) {
            source.commits = source.commits.saturating_add(1);
            source.callback_requests = source.callback_requests.saturating_add(callback_requests);
            source.redraw_commits = source.redraw_commits.saturating_add(u64::from(redraw));
        } else {
            self.other_commits = self.other_commits.saturating_add(1);
            self.other_callback_requests = self
                .other_callback_requests
                .saturating_add(callback_requests);
        }
        self.maybe_report();
    }

    pub(crate) fn record_callbacks(&mut self, surface: &WlSurface, count: u64) {
        if !self.enabled || count == 0 {
            return;
        }
        if let Some(source) = self.source_mut(surface) {
            source.callbacks_sent = source.callbacks_sent.saturating_add(count);
        } else {
            self.other_callbacks_sent = self.other_callbacks_sent.saturating_add(count);
        }
        self.maybe_report();
    }

    pub(crate) fn record_cycle(&mut self, kind: FrameCycleKind) {
        if !self.enabled {
            return;
        }
        match kind {
            FrameCycleKind::Submitted => {
                self.submitted_cycles = self.submitted_cycles.saturating_add(1);
            }
            FrameCycleKind::Estimated => {
                self.estimated_cycles = self.estimated_cycles.saturating_add(1);
            }
        }
        self.maybe_report();
    }

    fn source_mut(&mut self, surface: &WlSurface) -> Option<&mut SourceCounters> {
        let key = source_key(surface);
        if let Some(index) = self.sources.iter().position(|source| source.source == key) {
            return self.sources.get_mut(index);
        }
        if self.sources.len() == MAX_SOURCES {
            return None;
        }
        self.sources.push(SourceCounters {
            source: key,
            ..SourceCounters::default()
        });
        self.sources.last_mut()
    }

    fn maybe_report(&mut self) {
        if self.interval_started.elapsed() < REPORT_INTERVAL {
            return;
        }
        let mut commits = self.sources.iter().collect::<Vec<_>>();
        commits.sort_unstable_by_key(|source| std::cmp::Reverse(source.commits));
        let mut requests = self.sources.iter().collect::<Vec<_>>();
        requests.sort_unstable_by_key(|source| std::cmp::Reverse(source.callback_requests));
        let mut callbacks = self.sources.iter().collect::<Vec<_>>();
        callbacks.sort_unstable_by_key(|source| std::cmp::Reverse(source.callbacks_sent));
        info!(
            submitted_cycles = self.submitted_cycles,
            estimated_cycles = self.estimated_cycles,
            other_commits = self.other_commits,
            other_callback_requests = self.other_callback_requests,
            other_callbacks_sent = self.other_callbacks_sent,
            top_commits = %format_sources(&commits, |source| source.commits),
            top_callback_requests = %format_sources(&requests, |source| source.callback_requests),
            top_callbacks_sent = %format_sources(&callbacks, |source| source.callbacks_sent),
            "frame callback and commit attribution"
        );
        self.interval_started = Instant::now();
        self.sources.clear();
        self.other_commits = 0;
        self.other_callback_requests = 0;
        self.other_callbacks_sent = 0;
        self.submitted_cycles = 0;
        self.estimated_cycles = 0;
    }
}

fn source_key(surface: &WlSurface) -> String {
    let client = surface
        .client()
        .map_or_else(|| "dead".to_owned(), |client| format!("{:?}", client.id()));
    format!("client={client}/surface={:?}", surface.id())
}

fn format_sources(sources: &[&SourceCounters], value: impl Fn(&SourceCounters) -> u64) -> String {
    sources
        .iter()
        .filter_map(|source| {
            let count = value(source);
            (count > 0).then(|| format!("{}:{count}", source.source))
        })
        .take(TOP_SOURCES)
        .collect::<Vec<_>>()
        .join(",")
}
