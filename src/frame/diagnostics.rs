use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};

use smithay::{
    backend::renderer::element::RenderElementStates,
    desktop::utils::with_surfaces_surface_tree,
    reexports::wayland_server::{DisplayHandle, Resource, protocol::wl_surface::WlSurface},
    wayland::compositor::{BufferAssignment, Cacheable, SurfaceAttributes, with_states},
};
use tracing::info;

const REPORT_INTERVAL: Duration = Duration::from_secs(5);
const MAX_SOURCES: usize = 32;
const TOP_SOURCES: usize = 5;
const MAX_OUTPUT_CYCLES_PER_SURFACE: usize = 16;

#[derive(Clone, Copy)]
pub(crate) enum FrameCycleKind {
    Submitted,
    Estimated,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct OutputCycle {
    name: String,
    generation: u64,
}

#[derive(Default)]
struct SurfacePipelineState {
    buffer_sequence: Cell<u64>,
    last_buffer_commit_at: Cell<Option<Instant>>,
    last_submitted_buffers: RefCell<Vec<(OutputCycle, u64)>>,
}

#[derive(Default)]
enum BufferCommit {
    #[default]
    Unchanged,
    Attached(Instant),
    Removed,
}

impl Cacheable for BufferCommit {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        std::mem::take(self)
    }

    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        // Match Smithay's buffer assignment when synchronized commits coalesce.
        if !matches!(self, Self::Unchanged) {
            *into = self;
        }
    }
}

#[derive(Default)]
struct LatencyStats {
    samples: u64,
    total_us: u128,
    max_us: u64,
}

impl LatencyStats {
    fn record(&mut self, elapsed: Duration) {
        let micros = elapsed.as_micros().min(u128::from(u64::MAX)) as u64;
        self.samples = self.samples.saturating_add(1);
        self.total_us = self.total_us.saturating_add(u128::from(micros));
        self.max_us = self.max_us.max(micros);
    }

    fn average_us(&self) -> u64 {
        if self.samples == 0 {
            return 0;
        }
        (self.total_us / u128::from(self.samples)).min(u128::from(u64::MAX)) as u64
    }
}

#[derive(Default)]
struct SourceCounters {
    source: String,
    commits: u64,
    buffer_commits: u64,
    callback_requests: u64,
    callbacks_sent: u64,
    redraw_commits: u64,
    rendered_frames: u64,
    rendered_buffers: u64,
    rendered_cycles: Vec<OutputCycle>,
    presented_frames: u64,
    presented_buffers: u64,
    presented_cycles: Vec<OutputCycle>,
    commit_to_render: LatencyStats,
    commit_to_present: LatencyStats,
}

struct PendingSurfacePresentation {
    source: String,
    fresh_buffer: bool,
    buffer_committed_at: Option<Instant>,
}

struct PendingOutputFrame {
    cycle: OutputCycle,
    surfaces: Vec<PendingSurfacePresentation>,
}

struct OutputGeneration {
    name: String,
    generation: u64,
    active: bool,
}

pub(crate) struct FrameDiagnostics {
    enabled: bool,
    interval_started: Instant,
    sources: Vec<SourceCounters>,
    output_generations: Vec<OutputGeneration>,
    pending_output_frames: Vec<PendingOutputFrame>,
    other_commits: u64,
    other_redraw_commits: u64,
    other_buffer_commits: u64,
    other_callback_requests: u64,
    other_callbacks_sent: u64,
    other_rendered_frames: u64,
    other_rendered_buffers: u64,
    other_presented_frames: u64,
    other_presented_buffers: u64,
    submitted_cycles: u64,
    estimated_cycles: u64,
    replaced_pending_frames: u64,
    retired_pending_frames: u64,
    unattributed_presentations: u64,
}

impl FrameDiagnostics {
    pub(crate) fn new() -> Self {
        let enabled = std::env::var_os("SWEETS_PROFILE_RENDER")
            .and_then(|value| value.into_string().ok())
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        if enabled {
            info!(
                max_sources = MAX_SOURCES,
                "per-surface commit-to-presentation attribution enabled"
            );
        }
        Self::with_enabled(enabled)
    }

    fn with_enabled(enabled: bool) -> Self {
        Self {
            enabled,
            interval_started: Instant::now(),
            sources: Vec::new(),
            output_generations: Vec::new(),
            pending_output_frames: Vec::new(),
            other_commits: 0,
            other_redraw_commits: 0,
            other_buffer_commits: 0,
            other_callback_requests: 0,
            other_callbacks_sent: 0,
            other_rendered_frames: 0,
            other_rendered_buffers: 0,
            other_presented_frames: 0,
            other_presented_buffers: 0,
            submitted_cycles: 0,
            estimated_cycles: 0,
            replaced_pending_frames: 0,
            retired_pending_frames: 0,
            unattributed_presentations: 0,
        }
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn output_registered(&mut self, output: &str) {
        if !self.enabled {
            return;
        }
        let generation = if let Some(tracked) = self
            .output_generations
            .iter_mut()
            .find(|tracked| tracked.name == output)
        {
            tracked.generation = tracked.generation.wrapping_add(1).max(1);
            tracked.active = true;
            tracked.generation
        } else {
            self.output_generations.push(OutputGeneration {
                name: output.to_owned(),
                generation: 1,
                active: true,
            });
            1
        };
        info!(
            output,
            generation, "tracking output presentation generation"
        );
    }

    pub(crate) fn output_retired(&mut self, output: &str) {
        if !self.enabled {
            return;
        }
        if let Some(tracked) = self
            .output_generations
            .iter_mut()
            .find(|tracked| tracked.name == output)
        {
            tracked.active = false;
        }
        let before = self.pending_output_frames.len();
        self.pending_output_frames
            .retain(|pending| pending.cycle.name != output);
        self.retired_pending_frames = self
            .retired_pending_frames
            .saturating_add((before - self.pending_output_frames.len()) as u64);
    }

    pub(crate) fn prepare_commit(&self, surface: &WlSurface) {
        if !self.enabled {
            return;
        }
        with_states(surface, |states| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            let buffer_commit = match attributes.pending().buffer {
                Some(BufferAssignment::NewBuffer(_)) => BufferCommit::Attached(Instant::now()),
                Some(BufferAssignment::Removed) => BufferCommit::Removed,
                None => return,
            };
            *states.cached_state.get::<BufferCommit>().pending() = buffer_commit;
        });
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
        let buffer_commit = with_states(surface, |states| {
            let change = std::mem::take(states.cached_state.get::<BufferCommit>().current());
            let committed_at = match change {
                BufferCommit::Unchanged => return false,
                BufferCommit::Attached(committed_at) => Some(committed_at),
                BufferCommit::Removed => None,
            };
            let pipeline = states.data_map.get_or_insert(SurfacePipelineState::default);
            if committed_at.is_some() {
                pipeline
                    .buffer_sequence
                    .set(pipeline.buffer_sequence.get().wrapping_add(1).max(1));
            }
            pipeline.last_buffer_commit_at.set(committed_at);
            true
        });
        if let Some(source) = self.source_mut(surface) {
            source.commits = source.commits.saturating_add(1);
            source.buffer_commits = source
                .buffer_commits
                .saturating_add(u64::from(buffer_commit));
            source.callback_requests = source.callback_requests.saturating_add(callback_requests);
            source.redraw_commits = source.redraw_commits.saturating_add(u64::from(redraw));
        } else {
            self.other_commits = self.other_commits.saturating_add(1);
            self.other_redraw_commits = self.other_redraw_commits.saturating_add(u64::from(redraw));
            self.other_buffer_commits = self
                .other_buffer_commits
                .saturating_add(u64::from(buffer_commit));
            self.other_callback_requests = self
                .other_callback_requests
                .saturating_add(callback_requests);
        }
        self.maybe_report();
    }

    pub(crate) fn begin_output_submission(&mut self, output: &str) {
        if !self.enabled {
            return;
        }
        let cycle = self.ensure_output_cycle(output);
        if let Some(index) = self
            .pending_output_frames
            .iter()
            .position(|pending| pending.cycle.name == output)
        {
            self.pending_output_frames.remove(index);
            self.replaced_pending_frames = self.replaced_pending_frames.saturating_add(1);
        }
        self.pending_output_frames.push(PendingOutputFrame {
            cycle,
            surfaces: Vec::new(),
        });
    }

    pub(crate) fn record_rendered_surface_tree(
        &mut self,
        output: &str,
        root: &WlSurface,
        states: &RenderElementStates,
    ) {
        if !self.enabled {
            return;
        }
        let Some(cycle) = self
            .pending_output_frames
            .iter()
            .find(|pending| pending.cycle.name == output)
            .map(|pending| pending.cycle.clone())
        else {
            return;
        };
        let now = Instant::now();
        let mut samples = Vec::new();
        with_surfaces_surface_tree(root, |surface, surface_data| {
            if !states.element_was_presented(surface) {
                return;
            }
            let source = source_key(surface);
            if samples
                .iter()
                .any(|sample: &PendingSurfacePresentation| sample.source == source)
            {
                return;
            }
            let pipeline = surface_data
                .data_map
                .get_or_insert(SurfacePipelineState::default);
            let buffer_committed_at = pipeline.last_buffer_commit_at.get();
            let buffer_sequence = buffer_committed_at.map_or(0, |_| pipeline.buffer_sequence.get());
            let mut submitted = pipeline.last_submitted_buffers.borrow_mut();
            let fresh_buffer = record_submitted_buffer(&mut submitted, &cycle, buffer_sequence);
            samples.push(PendingSurfacePresentation {
                source,
                fresh_buffer,
                buffer_committed_at,
            });
        });

        for sample in samples {
            let already_recorded = self
                .pending_output_frames
                .iter()
                .find(|pending| pending.cycle == cycle)
                .is_some_and(|pending| {
                    pending
                        .surfaces
                        .iter()
                        .any(|existing| existing.source == sample.source)
                });
            if already_recorded {
                continue;
            }
            if let Some(source) = self.source_mut_by_key(&sample.source) {
                source.rendered_frames = source.rendered_frames.saturating_add(1);
                source.rendered_buffers = source
                    .rendered_buffers
                    .saturating_add(u64::from(sample.fresh_buffer));
                push_unique_cycle(&mut source.rendered_cycles, &cycle);
                if sample.fresh_buffer
                    && let Some(committed_at) = sample.buffer_committed_at
                {
                    source
                        .commit_to_render
                        .record(now.saturating_duration_since(committed_at));
                }
            } else {
                self.other_rendered_frames = self.other_rendered_frames.saturating_add(1);
                self.other_rendered_buffers = self
                    .other_rendered_buffers
                    .saturating_add(u64::from(sample.fresh_buffer));
            }
            if let Some(pending) = self
                .pending_output_frames
                .iter_mut()
                .find(|pending| pending.cycle == cycle)
            {
                pending.surfaces.push(sample);
            }
        }
    }

    pub(crate) fn record_output_presentation(&mut self, output: &str) {
        if !self.enabled {
            return;
        }
        let Some(index) = self
            .pending_output_frames
            .iter()
            .position(|pending| pending.cycle.name == output)
        else {
            self.unattributed_presentations = self.unattributed_presentations.saturating_add(1);
            self.maybe_report();
            return;
        };
        let pending = self.pending_output_frames.remove(index);
        let cycle = pending.cycle;
        let now = Instant::now();
        for sample in pending.surfaces {
            if let Some(source) = self.source_mut_by_key(&sample.source) {
                source.presented_frames = source.presented_frames.saturating_add(1);
                source.presented_buffers = source
                    .presented_buffers
                    .saturating_add(u64::from(sample.fresh_buffer));
                push_unique_cycle(&mut source.presented_cycles, &cycle);
                if sample.fresh_buffer
                    && let Some(committed_at) = sample.buffer_committed_at
                {
                    source
                        .commit_to_present
                        .record(now.saturating_duration_since(committed_at));
                }
            } else {
                self.other_presented_frames = self.other_presented_frames.saturating_add(1);
                self.other_presented_buffers = self
                    .other_presented_buffers
                    .saturating_add(u64::from(sample.fresh_buffer));
            }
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

    fn ensure_output_cycle(&mut self, output: &str) -> OutputCycle {
        if let Some(tracked) = self
            .output_generations
            .iter()
            .find(|tracked| tracked.name == output && tracked.active)
        {
            return OutputCycle {
                name: tracked.name.clone(),
                generation: tracked.generation,
            };
        }
        self.output_registered(output);
        let tracked = self
            .output_generations
            .iter()
            .find(|tracked| tracked.name == output && tracked.active)
            .expect("registering an output creates an active diagnostic generation");
        OutputCycle {
            name: tracked.name.clone(),
            generation: tracked.generation,
        }
    }

    fn source_mut(&mut self, surface: &WlSurface) -> Option<&mut SourceCounters> {
        self.source_mut_by_key(&source_key(surface))
    }

    fn source_mut_by_key(&mut self, key: &str) -> Option<&mut SourceCounters> {
        if let Some(index) = self.sources.iter().position(|source| source.source == key) {
            return self.sources.get_mut(index);
        }
        if self.sources.len() == MAX_SOURCES {
            return None;
        }
        self.sources.push(SourceCounters {
            source: key.to_owned(),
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
        let mut buffers = self.sources.iter().collect::<Vec<_>>();
        buffers.sort_unstable_by_key(|source| std::cmp::Reverse(source.buffer_commits));
        let mut requests = self.sources.iter().collect::<Vec<_>>();
        requests.sort_unstable_by_key(|source| std::cmp::Reverse(source.callback_requests));
        let mut callbacks = self.sources.iter().collect::<Vec<_>>();
        callbacks.sort_unstable_by_key(|source| std::cmp::Reverse(source.callbacks_sent));
        let mut redraws = self.sources.iter().collect::<Vec<_>>();
        redraws.sort_unstable_by_key(|source| std::cmp::Reverse(source.redraw_commits));
        let mut rendered = self.sources.iter().collect::<Vec<_>>();
        rendered.sort_unstable_by_key(|source| std::cmp::Reverse(source.rendered_buffers));
        let mut presented = self.sources.iter().collect::<Vec<_>>();
        presented.sort_unstable_by_key(|source| std::cmp::Reverse(source.presented_buffers));
        info!(
            output_generations = %format_output_generations(&self.output_generations),
            pending_output_frames = %format_pending_outputs(&self.pending_output_frames),
            submitted_cycles = self.submitted_cycles,
            estimated_cycles = self.estimated_cycles,
            replaced_pending_frames = self.replaced_pending_frames,
            retired_pending_frames = self.retired_pending_frames,
            unattributed_presentations = self.unattributed_presentations,
            other_commits = self.other_commits,
            other_redraw_commits = self.other_redraw_commits,
            other_buffer_commits = self.other_buffer_commits,
            other_callback_requests = self.other_callback_requests,
            other_callbacks_sent = self.other_callbacks_sent,
            other_rendered_frames = self.other_rendered_frames,
            other_rendered_buffers = self.other_rendered_buffers,
            other_presented_frames = self.other_presented_frames,
            other_presented_buffers = self.other_presented_buffers,
            top_commits = %format_sources(&commits, |source| source.commits),
            top_buffer_commits = %format_sources(&buffers, |source| source.buffer_commits),
            top_callback_requests = %format_sources(&requests, |source| source.callback_requests),
            top_callbacks_sent = %format_sources(&callbacks, |source| source.callbacks_sent),
            top_redraw_commits = %format_sources(&redraws, |source| source.redraw_commits),
            top_rendered = %format_pipeline_sources(&rendered, PipelineStage::Rendered),
            top_presented = %format_pipeline_sources(&presented, PipelineStage::Presented),
            "per-surface commit-to-presentation attribution"
        );
        self.interval_started = Instant::now();
        self.sources.clear();
        self.other_commits = 0;
        self.other_redraw_commits = 0;
        self.other_buffer_commits = 0;
        self.other_callback_requests = 0;
        self.other_callbacks_sent = 0;
        self.other_rendered_frames = 0;
        self.other_rendered_buffers = 0;
        self.other_presented_frames = 0;
        self.other_presented_buffers = 0;
        self.submitted_cycles = 0;
        self.estimated_cycles = 0;
        self.replaced_pending_frames = 0;
        self.retired_pending_frames = 0;
        self.unattributed_presentations = 0;
    }
}

fn source_key(surface: &WlSurface) -> String {
    let client = surface
        .client()
        .map_or_else(|| "dead".to_owned(), |client| format!("{:?}", client.id()));
    format!("client={client}/surface={:?}", surface.id())
}

fn record_submitted_buffer(
    submitted: &mut Vec<(OutputCycle, u64)>,
    cycle: &OutputCycle,
    buffer_sequence: u64,
) -> bool {
    if let Some((_, previous)) = submitted
        .iter_mut()
        .find(|(submitted_cycle, _)| submitted_cycle == cycle)
    {
        let fresh = buffer_sequence != 0 && *previous != buffer_sequence;
        *previous = buffer_sequence;
        return fresh;
    }
    if submitted.len() == MAX_OUTPUT_CYCLES_PER_SURFACE {
        submitted.remove(0);
    }
    submitted.push((cycle.clone(), buffer_sequence));
    buffer_sequence != 0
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

#[derive(Clone, Copy)]
enum PipelineStage {
    Rendered,
    Presented,
}

fn format_pipeline_sources(sources: &[&SourceCounters], stage: PipelineStage) -> String {
    sources
        .iter()
        .filter_map(|source| {
            let (frames, buffers, cycles, latency) = match stage {
                PipelineStage::Rendered => (
                    source.rendered_frames,
                    source.rendered_buffers,
                    &source.rendered_cycles,
                    &source.commit_to_render,
                ),
                PipelineStage::Presented => (
                    source.presented_frames,
                    source.presented_buffers,
                    &source.presented_cycles,
                    &source.commit_to_present,
                ),
            };
            (frames > 0).then(|| {
                format!(
                    "{}@{}:frames={frames}/buffers={buffers}/avg_us={}/max_us={}",
                    source.source,
                    format_cycles(cycles),
                    latency.average_us(),
                    latency.max_us
                )
            })
        })
        .take(TOP_SOURCES)
        .collect::<Vec<_>>()
        .join(",")
}

fn push_unique_cycle(cycles: &mut Vec<OutputCycle>, cycle: &OutputCycle) {
    if !cycles.contains(cycle) {
        cycles.push(cycle.clone());
    }
}

fn format_cycles(cycles: &[OutputCycle]) -> String {
    cycles
        .iter()
        .map(|cycle| format!("{}#{}", cycle.name, cycle.generation))
        .collect::<Vec<_>>()
        .join("+")
}

fn format_output_generations(outputs: &[OutputGeneration]) -> String {
    outputs
        .iter()
        .map(|output| {
            format!(
                "{}#{}:{}",
                output.name,
                output.generation,
                if output.active { "active" } else { "retired" }
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn format_pending_outputs(outputs: &[PendingOutputFrame]) -> String {
    outputs
        .iter()
        .map(|pending| {
            format!(
                "{}#{}:{}",
                pending.cycle.name,
                pending.cycle.generation,
                pending.surfaces.len()
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use smithay::{reexports::wayland_server::Display, wayland::compositor::Cacheable};

    use super::{
        BufferCommit, FrameDiagnostics, LatencyStats, MAX_OUTPUT_CYCLES_PER_SURFACE, OutputCycle,
        PendingOutputFrame, record_submitted_buffer,
    };

    #[test]
    fn coalesced_commits_keep_the_last_buffer_assignment_and_its_time() {
        let display = Display::<()>::new()
            .expect("private Wayland display")
            .handle();
        let first = Instant::now();
        let second = first + Duration::from_millis(10);
        let mut applied = BufferCommit::default();
        let mut pending = BufferCommit::Attached(first);

        pending.commit(&display).merge_into(&mut applied, &display);
        pending.commit(&display).merge_into(&mut applied, &display);
        assert!(matches!(applied, BufferCommit::Attached(at) if at == first));

        BufferCommit::Attached(second).merge_into(&mut applied, &display);
        assert!(matches!(applied, BufferCommit::Attached(at) if at == second));

        BufferCommit::Removed.merge_into(&mut applied, &display);
        BufferCommit::Unchanged.merge_into(&mut applied, &display);
        assert!(matches!(applied, BufferCommit::Removed));
    }

    #[test]
    fn output_reconnect_advances_the_diagnostic_generation() {
        let mut diagnostics = FrameDiagnostics::with_enabled(true);

        diagnostics.output_registered("DP-2");
        assert_eq!(diagnostics.ensure_output_cycle("DP-2").generation, 1);
        diagnostics.output_retired("DP-2");
        diagnostics.output_registered("DP-2");

        assert_eq!(diagnostics.ensure_output_cycle("DP-2").generation, 2);
    }

    #[test]
    fn retiring_an_output_discards_its_pending_presentation() {
        let mut diagnostics = FrameDiagnostics::with_enabled(true);
        diagnostics.output_registered("DP-2");
        diagnostics.pending_output_frames.push(PendingOutputFrame {
            cycle: OutputCycle {
                name: "DP-2".to_owned(),
                generation: 1,
            },
            surfaces: Vec::new(),
        });

        diagnostics.output_retired("DP-2");

        assert!(diagnostics.pending_output_frames.is_empty());
        assert_eq!(diagnostics.retired_pending_frames, 1);
    }

    #[test]
    fn latency_statistics_keep_average_and_worst_case() {
        let mut latency = LatencyStats::default();
        latency.record(Duration::from_micros(100));
        latency.record(Duration::from_micros(300));

        assert_eq!(latency.average_us(), 200);
        assert_eq!(latency.max_us, 300);
    }

    #[test]
    fn per_surface_output_history_is_freshness_aware_and_bounded() {
        let mut submitted = Vec::new();
        let first = OutputCycle {
            name: "DP-2".to_owned(),
            generation: 1,
        };
        assert!(record_submitted_buffer(&mut submitted, &first, 1));
        assert!(!record_submitted_buffer(&mut submitted, &first, 1));
        assert!(record_submitted_buffer(&mut submitted, &first, 2));

        for generation in 2..=(MAX_OUTPUT_CYCLES_PER_SURFACE as u64 + 4) {
            let cycle = OutputCycle {
                name: "DP-2".to_owned(),
                generation,
            };
            assert!(record_submitted_buffer(&mut submitted, &cycle, generation));
        }

        assert_eq!(submitted.len(), MAX_OUTPUT_CYCLES_PER_SURFACE);
        assert_eq!(submitted[0].0.generation, 5);
    }
}
