//! One geometry motion per view.
//!
//! Movement and resize were two state machines with the same shape: a phase
//! that starts at the source, runs a timeline, and finishes at the target; a
//! pending sample the renderer prepares; an accepted sample it settles on; and
//! the generation, output, spec and damage bookkeeping around them. They were
//! never simultaneous for one view - a relayout gives each member either a
//! translation or a resize, never both - so the pair was a `MotionKind` written
//! out twice.
//!
//! Two copies of a timing machine drift. This one already had: the resize copy
//! grew a `Held` phase that movement never received, so holding a presentation
//! froze one family and not the other.
//!
//! The shared machine lives in [`MotionCore`]; only the geometry each kind
//! interpolates differs.

use std::time::Duration;

use smithay::backend::renderer::{element::Id, utils::CommitCounter};

use crate::animation::{AnimationFrameSample, Timeline, TransitionGeneration};
use crate::layout::LayoutRect;

#[derive(Clone, Copy, Debug)]
pub(super) enum MotionPhase {
    Source,
    Running(Timeline),
    /// Frozen at its accepted sample while a newer round takes ownership.
    ///
    /// It carries the phase it was frozen from, because a capture that turns
    /// out to install no round has to give the motion back rather than leave
    /// it stopped: see [`MotionCore::resume`].
    Held(Option<Timeline>),
}

/// What accepting one prepared frame did to the motion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MotionAccept {
    /// The sample belonged to a superseded generation, or none was pending.
    Rejected,
    /// The timeline is now running, or continues to run.
    Running,
    /// The motion reached its target and should be retired.
    Endpoint,
}

/// Timing, identity and damage bookkeeping shared by every geometry motion.
pub(super) struct MotionCore {
    generation: TransitionGeneration,
    output_name: String,
    spec: sweets_config::AnimationSpec,
    phase: MotionPhase,
    damage_id: Id,
    damage_commit: CommitCounter,
    /// True while this motion may only be drawn on its own output.
    ///
    /// An ordinary layout motion is display-owned by the output pacing it, so
    /// curve overshoot cannot enter a neighbour. A motion that deliberately
    /// crosses the seam - a keyboard output move, or the drop that changed a
    /// window's output - is drawn wherever its geometry reaches, exactly like
    /// the drag it continues. Which kind of motion carries it does not change
    /// the answer, so it lives here rather than on one of them.
    exclusive_output: bool,
}

impl MotionCore {
    pub(super) fn new(
        generation: TransitionGeneration,
        output_name: String,
        spec: sweets_config::AnimationSpec,
    ) -> Self {
        Self {
            generation,
            output_name,
            spec,
            phase: MotionPhase::Source,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
            exclusive_output: false,
        }
    }

    pub(super) const fn set_exclusive_output(&mut self, exclusive_output: bool) {
        self.exclusive_output = exclusive_output;
    }

    pub(super) const fn exclusive_output(&self) -> bool {
        self.exclusive_output
    }

    pub(super) const fn generation(&self) -> TransitionGeneration {
        self.generation
    }

    pub(super) fn output_name(&self) -> &str {
        &self.output_name
    }

    pub(super) const fn is_source_phase(&self) -> bool {
        matches!(self.phase, MotionPhase::Source)
    }

    pub(super) const fn is_held(&self) -> bool {
        matches!(self.phase, MotionPhase::Held(_))
    }

    pub(super) const fn hold(&mut self) {
        self.phase = MotionPhase::Held(match self.phase {
            MotionPhase::Running(timeline) => Some(timeline),
            MotionPhase::Source => None,
            MotionPhase::Held(timeline) => timeline,
        });
    }

    /// Gives a held motion back to its own clock.
    ///
    /// A capture freezes every live motion so the round it is about to install
    /// can take them over. When no round follows - the action turned out to be
    /// a no-op - nothing else ever will: a held motion prepares no sample, so
    /// it asks for no frame, and with no active or queued round there is no
    /// timeout and nothing to settle it. The desktop then stays at the sample
    /// it was frozen on. Resuming on the original timeline is what makes that
    /// capture invisible, because the hold lasted one action.
    pub(super) const fn resume(&mut self) -> bool {
        let MotionPhase::Held(timeline) = self.phase else {
            return false;
        };
        self.phase = match timeline {
            Some(timeline) => MotionPhase::Running(timeline),
            None => MotionPhase::Source,
        };
        true
    }

    pub(super) fn damage_id(&self) -> &Id {
        &self.damage_id
    }

    pub(super) const fn damage_commit(&self) -> CommitCounter {
        self.damage_commit
    }

    /// Opens one frame sample.
    ///
    /// Returns the interpolation progress and whether this frame reaches the
    /// endpoint, or `None` when the motion is held and must not advance.
    pub(super) fn begin_sample(&mut self, sampled_at: Duration) -> Option<(f64, bool)> {
        let (progress, endpoint) = match self.phase {
            MotionPhase::Source => (0.0, false),
            MotionPhase::Running(timeline) => (
                timeline.bounded_progress(sampled_at),
                timeline.is_done(sampled_at),
            ),
            MotionPhase::Held(_) => return None,
        };
        self.damage_commit.increment();
        Some((progress, endpoint))
    }

    pub(super) fn frame(&self, sampled_at: Duration) -> AnimationFrameSample {
        AnimationFrameSample::new(self.generation, sampled_at)
    }

    /// Applies one prepared frame that the renderer accepted.
    pub(super) fn accept_frame(
        &mut self,
        frame: AnimationFrameSample,
        endpoint: bool,
    ) -> MotionAccept {
        if frame.generation() != self.generation {
            return MotionAccept::Rejected;
        }
        match self.phase {
            MotionPhase::Source => {
                let timeline = Timeline::from_config(true, 0.0, 1.0, frame.sampled_at(), self.spec)
                    .ok()
                    .flatten();
                if let Some(timeline) = timeline {
                    self.phase = MotionPhase::Running(timeline);
                    MotionAccept::Running
                } else {
                    MotionAccept::Endpoint
                }
            }
            MotionPhase::Running(_) if endpoint => MotionAccept::Endpoint,
            MotionPhase::Running(_) => MotionAccept::Running,
            MotionPhase::Held(_) => MotionAccept::Rejected,
        }
    }
}

/// The one geometry motion a view can own.
///
/// A relayout gives each member either a translation or a resize, never both,
/// so this is a kind rather than two fields. Later transition families become
/// further variants rather than further fields.
pub(super) enum GeometryMotion {
    Move(super::movement::WindowMovement),
    Resize(super::resize::WindowResize),
}

impl GeometryMotion {
    pub(super) const fn as_move(&self) -> Option<&super::movement::WindowMovement> {
        match self {
            Self::Move(movement) => Some(movement),
            Self::Resize(_) => None,
        }
    }

    pub(super) const fn as_move_mut(&mut self) -> Option<&mut super::movement::WindowMovement> {
        match self {
            Self::Move(movement) => Some(movement),
            Self::Resize(_) => None,
        }
    }

    pub(super) const fn as_resize(&self) -> Option<&super::resize::WindowResize> {
        match self {
            Self::Resize(resize) => Some(resize),
            Self::Move(_) => None,
        }
    }

    pub(super) const fn as_resize_mut(&mut self) -> Option<&mut super::resize::WindowResize> {
        match self {
            Self::Resize(resize) => Some(resize),
            Self::Move(_) => None,
        }
    }

    /// Gives this motion back to its own clock; see [`MotionCore::resume`].
    pub(super) const fn resume(&mut self) -> bool {
        match self {
            Self::Move(movement) => movement.resume(),
            Self::Resize(resize) => resize.resume(),
        }
    }

    /// The output this motion is drawing on.
    pub(super) fn output_name(&self) -> &str {
        match self {
            Self::Move(movement) => movement.output_name(),
            Self::Resize(resize) => resize.output_name(),
        }
    }

    /// True while this motion may only be drawn on [`Self::output_name`].
    pub(super) const fn exclusive_output(&self) -> bool {
        match self {
            Self::Move(movement) => movement.exclusive_output(),
            Self::Resize(resize) => resize.exclusive_output(),
        }
    }

    /// The outer and content rectangles the renderer last drew this view at.
    ///
    /// While a motion owns a view, this is where its pixels, its border and
    /// its backdrop effect are; the held presentation describes the topology
    /// the motion is still travelling to. The two differ by exactly the
    /// distance left to travel, so anything freezing the presentation - a
    /// close above all - has to freeze this one.
    pub(super) fn accepted_presentation(&self) -> (LayoutRect, LayoutRect) {
        match self {
            Self::Move(movement) => movement.accepted_presentation(),
            Self::Resize(resize) => resize.accepted_presentation(),
        }
    }
}

impl super::ShellState {
    /// Resumes every motion left held by a capture that installed no round.
    ///
    /// A capture freezes the live motions so the round it is about to install
    /// can take them over, but it runs before the action is known to change
    /// anything. An action the desktop rejects - a directional move at the
    /// edge of its layout, a resize already at its limit - leaves them frozen
    /// with no owner, no frame to advance them, no timeout and nothing for the
    /// settled audit to observe, so the desktop stays on the sample they were
    /// frozen at until some later action happens to capture again.
    ///
    /// Only an ownerless hold qualifies. An active round owns what it froze,
    /// and a queued one will replace it when it starts.
    pub(super) fn resume_ownerless_motions(&mut self) -> bool {
        let mut resumed = false;
        for view in &mut self.views {
            if let Some(motion) = view.motion.as_mut() {
                resumed |= motion.resume();
            }
        }
        resumed
    }
}

/// Whole-object transform math shared by every transition that scales, slides
/// or fades a complete window.
///
/// This lived in the opening module, which meant the visibility fade, the
/// special-workspace transition and hit testing all depended on one feature's
/// module for shared geometry. It belongs beside the shared machine instead.
pub(in crate::shell) fn whole_object_scale(
    spec: sweets_config::WindowAnimationSpec,
    visibility: f64,
) -> f64 {
    if spec.effect() != sweets_config::WindowAnimationType::Zoom {
        return 1.0;
    }
    let visibility = visibility.clamp(0.0, 1.0);
    let hidden = spec.scale().value();
    (hidden + (1.0 - hidden) * visibility).clamp(hidden, 1.0)
}

pub(in crate::shell) fn whole_object_offset(
    spec: sweets_config::WindowAnimationSpec,
    visibility: f64,
) -> (i32, i32) {
    if spec.effect() != sweets_config::WindowAnimationType::Slide {
        return (0, 0);
    }
    interpolate_offset(
        spec.direction().offset(spec.distance()),
        1.0 - visibility.clamp(0.0, 1.0),
    )
}

pub(in crate::shell) fn whole_object_endpoint_offset(
    spec: sweets_config::WindowAnimationSpec,
) -> (i32, i32) {
    if spec.effect() == sweets_config::WindowAnimationType::Slide {
        spec.direction().offset(spec.distance())
    } else {
        (0, 0)
    }
}

pub(in crate::shell) fn transform_layout_rect(
    rect: LayoutRect,
    anchor: LayoutRect,
    scale: f64,
    offset: (i32, i32),
) -> Option<LayoutRect> {
    let scaled = scale_layout_rect_about(rect, anchor, scale)?;
    Some(LayoutRect::new(
        (
            scaled.location.0.checked_add(offset.0)?,
            scaled.location.1.checked_add(offset.1)?,
        ),
        scaled.size,
    ))
}

pub(in crate::shell) fn transition_damage_bounds(
    outer: LayoutRect,
    endpoint_offset: (i32, i32),
    expansion: i32,
) -> smithay::utils::Rectangle<i32, smithay::utils::Logical> {
    let endpoint = transform_layout_rect(outer, outer, 1.0, endpoint_offset).unwrap_or(outer);
    let left = outer.location.0.min(endpoint.location.0);
    let top = outer.location.1.min(endpoint.location.1);
    let right = outer
        .location
        .0
        .saturating_add(outer.size.0)
        .max(endpoint.location.0.saturating_add(endpoint.size.0));
    let bottom = outer
        .location
        .1
        .saturating_add(outer.size.1)
        .max(endpoint.location.1.saturating_add(endpoint.size.1));
    expanded(
        LayoutRect::new(
            (left, top),
            (right.saturating_sub(left), bottom.saturating_sub(top)),
        ),
        expansion,
    )
}

pub(in crate::shell) fn scale_layout_rect_about(
    rect: LayoutRect,
    anchor: LayoutRect,
    scale: f64,
) -> Option<LayoutRect> {
    if !scale.is_finite() || scale <= 0.0 || !positive(rect) || !positive(anchor) {
        return None;
    }
    let center = (
        f64::from(anchor.location.0) + f64::from(anchor.size.0) / 2.0,
        f64::from(anchor.location.1) + f64::from(anchor.size.1) / 2.0,
    );
    let start = (
        center.0 + (f64::from(rect.location.0) - center.0) * scale,
        center.1 + (f64::from(rect.location.1) - center.1) * scale,
    );
    let end = (
        center.0 + (f64::from(rect.location.0.saturating_add(rect.size.0)) - center.0) * scale,
        center.1 + (f64::from(rect.location.1.saturating_add(rect.size.1)) - center.1) * scale,
    );
    let [left, top, right, bottom] = [start.0, start.1, end.0, end.1].map(|value| {
        (value.is_finite() && value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX))
            .then_some(value.round() as i32)
    });
    let (left, top, right, bottom) = (left?, top?, right?, bottom?);
    let width = right.checked_sub(left)?;
    let height = bottom.checked_sub(top)?;
    (width > 0 && height > 0).then_some(LayoutRect::new((left, top), (width, height)))
}

pub(in crate::shell) fn interpolate_offset(endpoint: (i32, i32), factor: f64) -> (i32, i32) {
    let factor = factor.clamp(0.0, 1.0);
    let interpolate = |value: i32| (f64::from(value) * factor).round() as i32;
    (interpolate(endpoint.0), interpolate(endpoint.1))
}

pub(in crate::shell) fn positive(rect: LayoutRect) -> bool {
    rect.size.0 > 0 && rect.size.1 > 0
}

pub(in crate::shell) fn expanded(
    rect: LayoutRect,
    amount: i32,
) -> smithay::utils::Rectangle<i32, smithay::utils::Logical> {
    smithay::utils::Rectangle::new(
        (
            rect.location.0.saturating_sub(amount),
            rect.location.1.saturating_sub(amount),
        )
            .into(),
        (
            rect.size.0.saturating_add(amount.saturating_mul(2)),
            rect.size.1.saturating_add(amount.saturating_mul(2)),
        )
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        MotionAccept, MotionCore, MotionPhase, scale_layout_rect_about, transition_damage_bounds,
    };
    use crate::layout::LayoutRect;
    use std::time::Duration;

    /// A capture freezes every live motion for the round it is about to
    /// install. An action the desktop rejects installs none, and a held motion
    /// opens no frame, so nothing else would ever start it again: the desktop
    /// stays on the sample it was frozen at until some later action captures.
    #[test]
    fn an_unclaimed_hold_returns_to_its_own_clock() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        let frame = core.frame(Duration::ZERO);
        assert_eq!(core.accept_frame(frame, false), MotionAccept::Running);
        let running = core.begin_sample(Duration::from_millis(50));
        assert!(running.is_some());

        core.hold();
        assert!(core.begin_sample(Duration::from_millis(50)).is_none());

        assert!(core.resume());
        assert!(!core.is_held());
        // The same clock, so a hold that lasted one action is invisible.
        assert_eq!(core.begin_sample(Duration::from_millis(50)), running);
        // Only a hold is released; a running motion is already its own owner.
        assert!(!core.resume());
    }

    #[test]
    fn a_held_motion_neither_samples_nor_accepts() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        core.hold();
        assert!(core.is_held());
        // Holding freezes the accepted sample: no new frame is opened, and a
        // frame prepared before the hold cannot advance the timeline.
        assert!(core.begin_sample(Duration::from_millis(10)).is_none());
        let frame = core.frame(Duration::from_millis(10));
        assert_eq!(core.accept_frame(frame, false), MotionAccept::Rejected);
    }

    #[test]
    fn the_first_accepted_frame_starts_the_timeline() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        assert!(core.is_source_phase());
        let (progress, endpoint) = core.begin_sample(Duration::ZERO).expect("source samples");
        assert!((progress - 0.0).abs() < f64::EPSILON);
        assert!(!endpoint);
        let frame = core.frame(Duration::ZERO);
        assert_eq!(core.accept_frame(frame, false), MotionAccept::Running);
        assert!(matches!(core.phase, MotionPhase::Running(_)));
    }

    #[test]
    fn a_superseded_generation_is_rejected() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        let stale = crate::animation::AnimationFrameSample::new(
            crate::animation::TransitionGeneration::FIRST.next(),
            Duration::ZERO,
        );
        assert_eq!(core.accept_frame(stale, true), MotionAccept::Rejected);
    }

    #[test]
    fn uniform_projection_keeps_content_and_outer_on_one_center() {
        let outer = LayoutRect::new((10, 20), (100, 80));
        let content = LayoutRect::new((12, 22), (96, 76));
        assert_eq!(
            scale_layout_rect_about(content, outer, 0.8),
            Some(LayoutRect::new((22, 30), (76, 60)))
        );
        assert_eq!(scale_layout_rect_about(outer, outer, 1.0), Some(outer));
        assert!(scale_layout_rect_about(outer, outer, f64::NAN).is_none());
        assert!(scale_layout_rect_about(outer, outer, 0.0).is_none());
    }

    #[test]
    fn slide_damage_covers_the_complete_swept_extent() {
        assert_eq!(
            transition_damage_bounds(LayoutRect::new((10, 20), (100, 80)), (-48, 0), 8),
            smithay::utils::Rectangle::new((-46, 12).into(), (164, 96).into())
        );
    }
}
