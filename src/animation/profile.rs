use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use tracing::info;

use crate::rendering::AnimationSnapshotStats;

const REPORT_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum AnimationFamily {
    Move,
    Resize,
    Open,
    Close,
    Minimize,
    Workspace,
    SpecialWorkspace,
    /// a layer-shell surface entering the scene. Unlike every family above it,
    /// this one can never hold the presentation.
    Layer,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum AnimationOwner {
    View(u64),
    Output(String),
    Layer(u64),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AnimationMember {
    pub(crate) family: AnimationFamily,
    pub(crate) owner: AnimationOwner,
    pub(crate) generation: u64,
    pub(crate) output: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct AnimationActivity {
    pub(crate) members: Vec<AnimationMember>,
}

impl AnimationActivity {
    fn on_output(&self, output: &str) -> usize {
        self.members
            .iter()
            .filter(|member| member.output == output)
            .count()
    }

    fn output_count(&self) -> usize {
        self.members
            .iter()
            .map(|member| member.output.as_str())
            .collect::<HashSet<_>>()
            .len()
    }
}

#[derive(Default)]
struct IntervalCounters {
    frames: u64,
    submitted_frames: u64,
    no_damage_frames: u64,
    cleanup_frames: u64,
    starts: u64,
    retargets: u64,
    fallbacks: u64,
    render_failures: u64,
    snapshots_created: u64,
    snapshots_reused: u64,
    snapshots_released: u64,
    snapshot_failures: u64,
    close_snapshots_created: u64,
    close_snapshots_reused: u64,
    close_snapshots_released: u64,
    max_active_transitions: usize,
    max_active_outputs: usize,
    max_live_snapshots: usize,
    max_live_snapshot_pixels: u64,
    max_live_close_snapshots: usize,
    max_failure_latches: usize,
    failure_overflow_latched: bool,
}

pub(crate) struct AnimationProfiler {
    enabled: bool,
    interval_started: Instant,
    interval: IntervalCounters,
    previous_members: HashMap<(AnimationFamily, AnimationOwner), u64>,
    previous_output_active: HashMap<String, usize>,
    previous_resources: HashMap<String, AnimationSnapshotStats>,
    current_resources: HashMap<String, AnimationSnapshotStats>,
}

impl AnimationProfiler {
    pub(crate) fn new() -> Self {
        let enabled = std::env::var_os("SWEETS_PROFILE_RENDER")
            .and_then(|value| value.into_string().ok())
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        if enabled {
            info!("animation lifecycle profiling enabled; reports are aggregate and bounded");
        }
        Self {
            enabled,
            interval_started: Instant::now(),
            interval: IntervalCounters::default(),
            previous_members: HashMap::new(),
            previous_output_active: HashMap::new(),
            previous_resources: HashMap::new(),
            current_resources: HashMap::new(),
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }

    #[cfg(test)]
    fn enabled_for_test() -> Self {
        Self {
            enabled: true,
            interval_started: Instant::now(),
            interval: IntervalCounters::default(),
            previous_members: HashMap::new(),
            previous_output_active: HashMap::new(),
            previous_resources: HashMap::new(),
            current_resources: HashMap::new(),
        }
    }

    pub(crate) fn record_frame(
        &mut self,
        output: &str,
        submitted: bool,
        fallbacks: u64,
        activity: AnimationActivity,
        resources: Option<AnimationSnapshotStats>,
    ) {
        if !self.enabled {
            return;
        }

        self.interval.frames = self.interval.frames.saturating_add(1);
        self.interval.submitted_frames = self
            .interval
            .submitted_frames
            .saturating_add(u64::from(submitted));
        self.interval.no_damage_frames = self
            .interval
            .no_damage_frames
            .saturating_add(u64::from(!submitted));
        self.interval.fallbacks = self.interval.fallbacks.saturating_add(fallbacks);
        self.interval.render_failures = self.interval.render_failures.saturating_add(fallbacks);

        let active_on_output = activity.on_output(output);
        let previous_active = self
            .previous_output_active
            .insert(output.to_owned(), active_on_output)
            .unwrap_or_default();
        if previous_active > 0 && active_on_output == 0 {
            self.interval.cleanup_frames = self.interval.cleanup_frames.saturating_add(1);
        }

        let current_members = activity
            .members
            .iter()
            .map(|member| ((member.family, member.owner.clone()), member.generation))
            .collect::<HashMap<_, _>>();
        for (owner, generation) in &current_members {
            match self.previous_members.get(owner) {
                Some(previous) if previous != generation => {
                    self.interval.retargets = self.interval.retargets.saturating_add(1);
                }
                None => self.interval.starts = self.interval.starts.saturating_add(1),
                _ => {}
            }
        }
        self.previous_members = current_members;
        self.interval.max_active_transitions = self
            .interval
            .max_active_transitions
            .max(activity.members.len());
        self.interval.max_active_outputs = self
            .interval
            .max_active_outputs
            .max(activity.output_count());

        if let Some(resources) = resources {
            let previous = self
                .previous_resources
                .insert(output.to_owned(), resources)
                .unwrap_or_default();
            self.interval.snapshots_created = self
                .interval
                .snapshots_created
                .saturating_add(counter_delta(resources.created, previous.created));
            self.interval.snapshots_reused = self
                .interval
                .snapshots_reused
                .saturating_add(counter_delta(resources.reused, previous.reused));
            self.interval.snapshots_released = self
                .interval
                .snapshots_released
                .saturating_add(counter_delta(resources.released, previous.released));
            self.interval.snapshot_failures = self
                .interval
                .snapshot_failures
                .saturating_add(counter_delta(resources.failures, previous.failures));
            self.interval.close_snapshots_created = self
                .interval
                .close_snapshots_created
                .saturating_add(counter_delta(
                    resources.close_created,
                    previous.close_created,
                ));
            self.interval.close_snapshots_reused = self
                .interval
                .close_snapshots_reused
                .saturating_add(counter_delta(resources.close_reused, previous.close_reused));
            self.interval.close_snapshots_released = self
                .interval
                .close_snapshots_released
                .saturating_add(counter_delta(
                    resources.close_released,
                    previous.close_released,
                ));
            self.current_resources.insert(output.to_owned(), resources);
            let live_entries = self
                .current_resources
                .values()
                .map(|stats| stats.live_entries)
                .sum();
            let live_pixels = self
                .current_resources
                .values()
                .map(|stats| stats.live_pixels)
                .sum();
            self.interval.max_live_snapshots = self.interval.max_live_snapshots.max(live_entries);
            self.interval.max_live_snapshot_pixels =
                self.interval.max_live_snapshot_pixels.max(live_pixels);
            let live_close_entries = self
                .current_resources
                .values()
                .map(|stats| stats.live_close_entries)
                .sum();
            self.interval.max_live_close_snapshots = self
                .interval
                .max_live_close_snapshots
                .max(live_close_entries);
            self.interval.max_failure_latches = self
                .interval
                .max_failure_latches
                .max(resources.failure_latches);
            self.interval.failure_overflow_latched |= resources.failure_overflow_latched;
        }

        if self.interval_started.elapsed() >= REPORT_INTERVAL {
            self.report();
        }
    }

    pub(crate) fn retain_outputs(&mut self, outputs: &[String]) {
        if !self.enabled {
            return;
        }
        self.previous_output_active
            .retain(|output, _| outputs.contains(output));
        self.previous_resources
            .retain(|output, _| outputs.contains(output));
        self.current_resources
            .retain(|output, _| outputs.contains(output));
    }

    fn report(&mut self) {
        info!(
            frames = self.interval.frames,
            submitted_frames = self.interval.submitted_frames,
            no_damage_frames = self.interval.no_damage_frames,
            cleanup_frames = self.interval.cleanup_frames,
            starts = self.interval.starts,
            retargets = self.interval.retargets,
            fallbacks = self.interval.fallbacks,
            render_failures = self.interval.render_failures,
            snapshots_created = self.interval.snapshots_created,
            snapshots_reused = self.interval.snapshots_reused,
            snapshots_released = self.interval.snapshots_released,
            snapshot_failures = self.interval.snapshot_failures,
            close_snapshots_created = self.interval.close_snapshots_created,
            close_snapshots_reused = self.interval.close_snapshots_reused,
            close_snapshots_released = self.interval.close_snapshots_released,
            max_active_transitions = self.interval.max_active_transitions,
            max_active_outputs = self.interval.max_active_outputs,
            max_live_snapshots = self.interval.max_live_snapshots,
            max_live_snapshot_pixels = self.interval.max_live_snapshot_pixels,
            max_live_close_snapshots = self.interval.max_live_close_snapshots,
            max_failure_latches = self.interval.max_failure_latches,
            failure_overflow_latched = self.interval.failure_overflow_latched,
            "animation lifecycle profile"
        );
        self.interval_started = Instant::now();
        self.interval = IntervalCounters::default();
    }
}

fn counter_delta(current: u64, previous: u64) -> u64 {
    current.checked_sub(previous).unwrap_or(current)
}

#[cfg(test)]
mod tests {
    use super::{
        AnimationActivity, AnimationFamily, AnimationMember, AnimationOwner, AnimationProfiler,
        counter_delta,
    };
    use crate::rendering::AnimationSnapshotStats;

    #[test]
    fn renderer_replacement_restarts_cumulative_resource_counters() {
        assert_eq!(counter_delta(9, 4), 5);
        assert_eq!(counter_delta(2, 9), 2);
    }

    #[test]
    fn thousands_of_retargets_keep_profile_state_bounded_and_count_cleanup_once() {
        let mut profiler = AnimationProfiler::enabled_for_test();
        for generation in 1..=2_000 {
            profiler.record_frame(
                "test",
                true,
                0,
                AnimationActivity {
                    members: vec![AnimationMember {
                        family: AnimationFamily::Move,
                        owner: AnimationOwner::View(7),
                        generation,
                        output: "test".to_owned(),
                    }],
                },
                Some(AnimationSnapshotStats {
                    created: generation,
                    reused: generation.saturating_mul(2),
                    released: generation.saturating_sub(1),
                    live_entries: 1,
                    live_pixels: 8_000,
                    max_live_entries: 1,
                    max_live_pixels: 8_000,
                    ..AnimationSnapshotStats::default()
                }),
            );
        }
        profiler.record_frame(
            "test",
            false,
            0,
            AnimationActivity::default(),
            Some(AnimationSnapshotStats {
                created: 2_000,
                reused: 4_000,
                released: 2_000,
                ..AnimationSnapshotStats::default()
            }),
        );

        assert_eq!(profiler.interval.starts, 1);
        assert_eq!(profiler.interval.retargets, 1_999);
        assert_eq!(profiler.interval.cleanup_frames, 1);
        assert_eq!(profiler.interval.max_active_transitions, 1);
        assert_eq!(profiler.interval.max_active_outputs, 1);
        assert_eq!(profiler.interval.max_live_snapshots, 1);
        assert_eq!(profiler.interval.snapshots_created, 2_000);
        assert_eq!(profiler.interval.snapshots_reused, 4_000);
        assert_eq!(profiler.interval.snapshots_released, 2_000);
        assert_eq!(profiler.previous_members.len(), 0);
        assert_eq!(profiler.previous_output_active.len(), 1);
        assert_eq!(profiler.previous_resources.len(), 1);
    }
}
