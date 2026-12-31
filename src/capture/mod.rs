mod batch;
mod buffer;
mod target;

use std::{collections::HashMap, error::Error, fmt, rc::Rc};

use smithay::backend::{
    allocator::{Fourcc, format::FormatSet},
    drm::DrmNode,
    renderer::{damage::OutputDamageTracker, element::Element, gles::GlesMapping, sync::SyncPoint},
};
use smithay::output::OutputNoMode;

pub(crate) use batch::BatchReadbacks;
pub(crate) use buffer::CaptureBuffer;
pub(crate) use target::{CaptureSource, CaptureTarget};

pub(crate) const CAPTURE_BYTES_PER_PIXEL: u32 = 4;
pub(crate) const MAX_CAPTURE_AREA: u64 = 33_554_432;
pub(crate) const MAX_PENDING_CAPTURE_BYTES: u64 = 268_435_456;
pub(crate) const MAX_PENDING_CAPTURES: usize = 8;

/// what a scene is being assembled for
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ScenePurpose {
    Display,
    Capture(sweets_config::CaptureKind),
}

impl ScenePurpose {
    /// whether one resolved block-out rule replaces its owner in this scene
    pub(crate) fn blocks(self, rule: sweets_config::BlockOutFrom) -> bool {
        match self {
            Self::Display => false,
            Self::Capture(kind) => rule.blocks(kind),
        }
    }

    pub(crate) fn block_out(
        self,
        rule: sweets_config::BlockOut,
    ) -> Option<sweets_config::BlockOutStyle> {
        self.blocks(rule.from).then_some(rule.style)
    }

    pub(crate) const fn may_block(self) -> bool {
        matches!(self, Self::Capture(_))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CaptureMode {
    Immediate,
    Damage(u64),
}

#[derive(Clone, Debug)]
pub(crate) enum CaptureOutcome {
    Captured {
        sync: Option<SyncPoint>,
        readback: Option<Rc<GlesMapping>>,
    },
    NoDamage,
    Deferred,
}

pub(crate) struct CaptureDamageTracker {
    tracker: OutputDamageTracker,
    clear_color: Option<[f32; 4]>,
    /// the last drawn frame of its output this stream was compared with
    pub(crate) seen_frame: Option<u64>,
}

impl CaptureDamageTracker {
    fn new(target: &CaptureTarget) -> Self {
        Self {
            tracker: OutputDamageTracker::new(target.buffer_size, target.scale(), target.transform),
            clear_color: None,
            seen_frame: None,
        }
    }

    pub(crate) fn has_damage(
        &mut self,
        elements: &[impl Element],
        clear_color: [f32; 4],
    ) -> Result<bool, OutputNoMode> {
        // Smithay's damage-only pass has no clear colour input. Age zero forces full damage.
        let age = usize::from(self.clear_color == Some(clear_color));
        let (damage, _) = self.tracker.damage_output(age, elements)?;
        self.clear_color = Some(clear_color);
        Ok(damage.is_some())
    }
}

#[derive(Default)]
pub(crate) struct CaptureEngine {
    trackers: HashMap<u64, (CaptureTarget, CaptureDamageTracker)>,
    generation: u64,
    in_flight: usize,
}

impl CaptureEngine {
    pub(crate) fn tracker(
        &mut self,
        stream: u64,
        target: &CaptureTarget,
    ) -> &mut CaptureDamageTracker {
        let tracked = self
            .trackers
            .entry(stream)
            .or_insert_with(|| (target.clone(), CaptureDamageTracker::new(target)));
        if tracked.0 != *target {
            *tracked = (target.clone(), CaptureDamageTracker::new(target));
        }
        &mut tracked.1
    }

    /// true when nothing was drawn since this stream last looked at this target
    pub(crate) fn has_seen(&self, stream: u64, target: &CaptureTarget, frame: u64) -> bool {
        self.trackers
            .get(&stream)
            .is_some_and(|(tracked, tracker)| {
                tracked == target && tracker.seen_frame == Some(frame)
            })
    }

    pub(crate) fn reset_stream_damage(&mut self, stream: u64) {
        self.trackers.remove(&stream);
    }

    pub(crate) fn retain_outputs(&mut self, names: &[String]) {
        self.trackers
            .retain(|_, (target, _)| names.contains(&target.output_name));
    }

    pub(crate) fn retain_streams(&mut self, streams: &[u64]) {
        self.trackers.retain(|stream, _| streams.contains(stream));
    }

    pub(crate) fn invalidate(&mut self) {
        self.trackers.clear();
        self.generation = self.generation.wrapping_add(1);
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn in_flight(&self) -> usize {
        self.in_flight
    }

    pub(crate) fn begin_sync(&mut self) {
        self.in_flight += 1;
    }

    pub(crate) fn finish_sync(&mut self) {
        self.in_flight = self.in_flight.saturating_sub(1);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CaptureDmaConfig {
    pub(crate) node: DrmNode,
    pub(crate) formats: FormatSet,
}

impl CaptureDmaConfig {
    pub(crate) fn xrgb_formats(&self) -> Vec<(Fourcc, Vec<smithay::backend::allocator::Modifier>)> {
        self.formats_for(Fourcc::Xrgb8888)
    }

    pub(crate) fn argb_formats(&self) -> Vec<(Fourcc, Vec<smithay::backend::allocator::Modifier>)> {
        self.formats_for(Fourcc::Argb8888)
    }

    fn formats_for(
        &self,
        code: Fourcc,
    ) -> Vec<(Fourcc, Vec<smithay::backend::allocator::Modifier>)> {
        let modifiers = self
            .formats
            .iter()
            .filter(|format| format.code == code)
            .map(|format| format.modifier)
            .collect::<Vec<_>>();
        (!modifiers.is_empty())
            .then_some((code, modifiers))
            .into_iter()
            .collect()
    }

    fn accepts(&self, expected: Fourcc, format: smithay::backend::allocator::Format) -> bool {
        format.code == expected && self.formats.contains(&format)
    }
}

pub(crate) fn capture_queue_fits(
    pending_count: usize,
    pending_bytes: u64,
    request_bytes: u64,
) -> bool {
    pending_count < MAX_PENDING_CAPTURES
        && pending_bytes
            .checked_add(request_bytes)
            .is_some_and(|total| total <= MAX_PENDING_CAPTURE_BYTES)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CaptureError {
    MissingMode,
    InvalidScale,
    InvalidRegion,
    BufferTooLarge,
    UnsupportedBuffer,
    InvalidBuffer,
}

impl fmt::Display for CaptureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::MissingMode => "capture output has no active mode",
            Self::InvalidScale => "capture output has an invalid scale",
            Self::InvalidRegion => "capture region is empty or outside the output",
            Self::BufferTooLarge => "capture exceeds the bounded pixel or byte limit",
            Self::UnsupportedBuffer => "capture buffer type is unsupported",
            Self::InvalidBuffer => "capture buffer does not match the advertised constraints",
        };
        formatter.write_str(message)
    }
}

impl Error for CaptureError {}

#[cfg(test)]
mod tests {
    use smithay::{
        backend::renderer::{damage::OutputDamageTracker, element::solid::SolidColorRenderElement},
        output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
        utils::Transform,
    };

    use super::{
        CaptureDamageTracker, CaptureEngine, CaptureTarget, MAX_PENDING_CAPTURE_BYTES,
        MAX_PENDING_CAPTURES, capture_queue_fits,
    };

    #[test]
    fn the_display_scene_is_never_blocked_and_a_capture_scene_follows_its_rule() {
        use sweets_config::BlockOutFrom;

        use super::ScenePurpose;

        const STREAM: ScenePurpose = ScenePurpose::Capture(sweets_config::CaptureKind::Stream);
        const ONE_SHOT: ScenePurpose = ScenePurpose::Capture(sweets_config::CaptureKind::OneShot);

        for rule in [
            BlockOutFrom::None,
            BlockOutFrom::Screencast,
            BlockOutFrom::ScreenCapture,
        ] {
            assert!(!ScenePurpose::Display.blocks(rule));
        }
        assert!(!ScenePurpose::Display.may_block());

        assert!(STREAM.blocks(BlockOutFrom::Screencast));
        assert!(!ONE_SHOT.blocks(BlockOutFrom::Screencast));
        assert!(ONE_SHOT.blocks(BlockOutFrom::ScreenCapture));
        assert!(!STREAM.blocks(BlockOutFrom::None));

        assert!(STREAM.may_block());
        assert!(ONE_SHOT.may_block());
    }

    #[test]
    fn capture_queue_bounds_count_bytes_and_overflow() {
        assert!(capture_queue_fits(0, 0, 4));
        assert!(!capture_queue_fits(MAX_PENDING_CAPTURES, 0, 4));
        assert!(capture_queue_fits(
            MAX_PENDING_CAPTURES - 1,
            MAX_PENDING_CAPTURE_BYTES - 4,
            4,
        ));
        assert!(!capture_queue_fits(
            MAX_PENDING_CAPTURES - 1,
            MAX_PENDING_CAPTURE_BYTES - 3,
            4,
        ));
        assert!(!capture_queue_fits(0, u64::MAX, 1));
    }

    #[test]
    fn clear_colour_changes_damage_an_empty_capture_once() {
        let mut tracker = CaptureDamageTracker {
            tracker: OutputDamageTracker::new((400, 240), 1.0, Transform::Normal),
            clear_color: None,
            seen_frame: None,
        };
        let scene: [SolidColorRenderElement; 0] = [];
        let first = [1.0, 0.0, 0.0, 1.0];
        let second = [0.0, 1.0, 0.0, 1.0];
        for (color, damaged) in [
            (first, true),
            (first, false),
            (second, true),
            (second, false),
        ] {
            assert_eq!(
                tracker
                    .has_damage(&scene, color)
                    .expect("static capture target"),
                damaged
            );
        }
    }

    #[test]
    fn damage_trackers_follow_live_streams_and_replace_changed_targets() {
        let output = Output::new(
            "capture-test".to_owned(),
            PhysicalProperties {
                size: (600, 340).into(),
                subpixel: Subpixel::Unknown,
                make: "Sweets".to_owned(),
                model: "Test".to_owned(),
                serial_number: "Test".to_owned(),
            },
        );
        let mode = Mode {
            size: (1920, 1080).into(),
            refresh: 60_000,
        };
        output.change_current_state(
            Some(mode),
            Some(Transform::Normal),
            Some(Scale::Fractional(1.0)),
            Some((0, 0).into()),
        );
        let first = CaptureTarget::full(&output, false).expect("test output has a mode");
        let second = CaptureTarget::region(
            &output,
            smithay::utils::Rectangle::new((10, 10).into(), (100, 100).into()),
            false,
        )
        .expect("test region is valid");

        let mut engine = CaptureEngine::default();
        let _ = engine.tracker(1, &first);
        let _ = engine.tracker(2, &first);
        assert_eq!(engine.trackers.len(), 2);

        let _ = engine.tracker(1, &second);
        assert_eq!(engine.trackers.len(), 2);
        assert_eq!(
            engine.trackers.get(&1).map(|tracked| &tracked.0),
            Some(&second)
        );

        engine.retain_streams(&[2]);
        assert_eq!(engine.trackers.len(), 1);
        assert!(engine.trackers.contains_key(&2));

        engine.tracker(2, &first).seen_frame = Some(5);
        assert!(engine.has_seen(2, &first, 5));
        assert!(!engine.has_seen(2, &first, 6));
        assert!(!engine.has_seen(2, &second, 5));
        // a reload can change the picture without a drawn frame
        engine.invalidate();
        assert!(!engine.has_seen(2, &first, 5));
    }
}
