use std::time::{Duration, Instant};

use smithay::{
    backend::renderer::{damage::OutputDamageTracker, element::Id, utils::CommitCounter},
    output::Output,
};
use tracing::info;

use crate::rendering::OptimizedBlurStats;

const REPORT_INTERVAL: Duration = Duration::from_secs(5);

pub(super) struct RenderProfiler {
    enabled: bool,
    output: String,
    damage_tracker: Option<OutputDamageTracker>,
    interval_started: Instant,
    frames: u64,
    queued: u64,
    no_damage: u64,
    direct_scanout: u64,
    hardware_cursor: u64,
    cursor_only: u64,
    sync_waits: u64,
    render_micros: u128,
    sync_micros: u128,
    damage_rectangles: u64,
    damage_pixels: u64,
    last_primary: Option<(Id, CommitCounter)>,
    blur_interval_start: OptimizedBlurStats,
    blur_latest: OptimizedBlurStats,
}

pub(super) struct RenderProfileSample {
    pub(super) queued: bool,
    pub(super) no_damage: bool,
    pub(super) direct_primary: Option<(Id, CommitCounter)>,
    pub(super) hardware_cursor: bool,
    pub(super) sync_waited: bool,
    pub(super) render_time: Duration,
    pub(super) sync_time: Duration,
    pub(super) damage_rectangles: usize,
    pub(super) damage_pixels: u64,
    pub(super) optimized_blur: OptimizedBlurStats,
}

impl RenderProfiler {
    pub(super) fn new(output: &Output) -> Self {
        let enabled = std::env::var_os("SWEETS_PROFILE_RENDER")
            .and_then(|value| value.into_string().ok())
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        if enabled {
            info!(
                output = output.name(),
                "native render profiling enabled; reports use age-1 diagnostic damage"
            );
        }
        Self {
            enabled,
            output: output.name(),
            damage_tracker: enabled.then(|| OutputDamageTracker::from_output(output)),
            interval_started: Instant::now(),
            frames: 0,
            queued: 0,
            no_damage: 0,
            direct_scanout: 0,
            hardware_cursor: 0,
            cursor_only: 0,
            sync_waits: 0,
            render_micros: 0,
            sync_micros: 0,
            damage_rectangles: 0,
            damage_pixels: 0,
            last_primary: None,
            blur_interval_start: OptimizedBlurStats::default(),
            blur_latest: OptimizedBlurStats::default(),
        }
    }

    pub(super) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn damage_tracker(&mut self) -> Option<&mut OutputDamageTracker> {
        self.damage_tracker.as_mut()
    }

    pub(super) fn record(&mut self, sample: RenderProfileSample) {
        if !self.enabled {
            return;
        }
        self.frames += 1;
        self.queued += u64::from(sample.queued);
        self.no_damage += u64::from(sample.no_damage);
        self.hardware_cursor += u64::from(sample.hardware_cursor);
        self.sync_waits += u64::from(sample.sync_waited);
        self.render_micros += sample.render_time.as_micros();
        self.sync_micros += sample.sync_time.as_micros();
        self.damage_rectangles += sample.damage_rectangles as u64;
        self.damage_pixels += sample.damage_pixels;
        self.blur_latest = sample.optimized_blur;

        if let Some(primary) = sample.direct_primary {
            self.direct_scanout += 1;
            if self.last_primary.as_ref() == Some(&primary)
                && sample.hardware_cursor
                && sample.queued
            {
                self.cursor_only += 1;
            }
            self.last_primary = Some(primary);
        } else {
            self.last_primary = None;
        }

        if self.interval_started.elapsed() >= REPORT_INTERVAL {
            self.report();
        }
    }

    pub(super) fn reset(&mut self, output: &Output) {
        if !self.enabled {
            return;
        }
        self.damage_tracker = Some(OutputDamageTracker::from_output(output));
        self.last_primary = None;
    }

    fn report(&mut self) {
        let optimized = self.blur_latest.saturating_delta(self.blur_interval_start);
        let average_render_micros = if self.frames == 0 {
            0
        } else {
            self.render_micros / self.frames as u128
        };
        info!(
            output = self.output,
            frames = self.frames,
            queued = self.queued,
            no_damage = self.no_damage,
            direct_scanout = self.direct_scanout,
            hardware_cursor = self.hardware_cursor,
            cursor_only = self.cursor_only,
            sync_waits = self.sync_waits,
            average_render_micros,
            sync_micros = self.sync_micros,
            age1_damage_rectangles = self.damage_rectangles,
            age1_damage_pixels = self.damage_pixels,
            optimized_resource_sets = optimized.resource_sets,
            optimized_source_renders = optimized.source_renders,
            optimized_blur_renders = optimized.blur_renders,
            optimized_releases = optimized.releases,
            optimized_failures = optimized.failures,
            optimized_occlusion_culls = optimized.occlusion_culls,
            "native render profile"
        );
        self.blur_interval_start = self.blur_latest;
        self.interval_started = Instant::now();
        self.frames = 0;
        self.queued = 0;
        self.no_damage = 0;
        self.direct_scanout = 0;
        self.hardware_cursor = 0;
        self.cursor_only = 0;
        self.sync_waits = 0;
        self.render_micros = 0;
        self.sync_micros = 0;
        self.damage_rectangles = 0;
        self.damage_pixels = 0;
    }
}
