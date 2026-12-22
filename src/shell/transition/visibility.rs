//! whole-object visibility transition.

use std::time::Duration;

use smithay::backend::renderer::{element::Id, utils::CommitCounter};

use crate::{
    animation::{AnimationFrameSample, Timeline, TransitionGeneration},
    desktop::ViewId,
    layout::{LayoutRect, SlideTie},
};

use crate::shell::hit_test::SceneDamage;

/// which endpoint the transition is travelling towards. Visibility is always
/// expressed as 1.0 present and 0.0 hidden, so both directions share one
/// timeline space and one set of whole-object transforms.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum VisibilityDirection {
    /// closing, vacating, or minimizing: present towards hidden.
    Out,
    /// restoring a minimized window: hidden towards present.
    In,
}

impl VisibilityDirection {
    const fn endpoint(self) -> f64 {
        match self {
            Self::Out => 0.0,
            Self::In => 1.0,
        }
    }
}

/// records whether a slide direction was fixed, derived, or defaulted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum SlideResolution {
    /// the origin named a direction outright, so nothing was consulted
    Fixed,
    /// `auto`, and the object's own position answered
    Derived,
    /// `auto`, and nothing could be derived, so the default axis was used
    Fallback,
}

impl SlideResolution {
    pub(in crate::shell) const fn name(self, derived: &'static str) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Derived => derived,
            Self::Fallback => "default",
        }
    }

    const fn of(origin: sweets_config::SlideOrigin, derived: bool) -> Self {
        match origin {
            sweets_config::SlideOrigin::Fixed(_) => Self::Fixed,
            sweets_config::SlideOrigin::Auto if derived => Self::Derived,
            sweets_config::SlideOrigin::Auto => Self::Fallback,
        }
    }
}

/// one visual with its resolved slide direction and distance.
#[derive(Clone, Copy, Debug)]
pub(in crate::shell) struct ResolvedVisibility {
    spec: sweets_config::WindowAnimationSpec,
    direction: sweets_config::WindowAnimationDirection,
    distance: sweets_config::WindowAnimationDistance,
    resolution: SlideResolution,
}

impl ResolvedVisibility {
    pub(in crate::shell) const fn new(
        spec: sweets_config::WindowAnimationSpec,
        direction: sweets_config::WindowAnimationDirection,
        distance: sweets_config::WindowAnimationDistance,
    ) -> Self {
        Self {
            spec,
            direction,
            distance,
            resolution: SlideResolution::of(spec.origin(), true),
        }
    }

    pub(in crate::shell) fn measured(
        spec: sweets_config::WindowAnimationSpec,
        slot: LayoutRect,
        object: LayoutRect,
        work_area: LayoutRect,
        output: LayoutRect,
        tie: SlideTie,
    ) -> Self {
        let mut derived = false;
        let (direction, distance) = spec.resolve(
            || {
                let edge = super::motion::slot_direction(slot, work_area, tie);
                derived = edge.is_some();
                edge
            },
            |direction| super::motion::slide_clearing(object, output, direction),
        );
        Self {
            spec,
            direction,
            distance,
            resolution: SlideResolution::of(spec.origin(), derived),
        }
    }

    pub(in crate::shell) const fn spec(self) -> sweets_config::WindowAnimationSpec {
        self.spec
    }

    pub(in crate::shell) const fn direction(self) -> sweets_config::WindowAnimationDirection {
        self.direction
    }

    pub(in crate::shell) const fn distance(self) -> sweets_config::WindowAnimationDistance {
        self.distance
    }

    pub(in crate::shell) const fn resolution(self) -> SlideResolution {
        self.resolution
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingVisibilitySample {
    frame: AnimationFrameSample,
    progress: f64,
    scale: f64,
    offset: (i32, i32),
    endpoint: bool,
}

#[derive(Clone, Copy, Default)]
enum TransformProgress {
    #[default]
    Bounded,
    Curve,
}

#[derive(Clone, Copy, Debug)]
enum VisibilityPhase {
    /// held at the last accepted sample until its owner releases it
    Waiting(VisibilityDirection),
    /// released, presenting the exact source sample the timeline starts from
    Source(VisibilityDirection),
    Running {
        timeline: Timeline,
        direction: VisibilityDirection,
    },
}

pub(in crate::shell) struct WindowVisibilityFade {
    generation: TransitionGeneration,
    outer: LayoutRect,
    direction: sweets_config::WindowAnimationDirection,
    distance: sweets_config::WindowAnimationDistance,
    accepted_progress: f64,
    transform_progress: TransformProgress,
    accepted_scale: f64,
    accepted_offset: (i32, i32),
    pending: Option<PendingVisibilitySample>,
    accepted_at: Option<Duration>,
    phase: VisibilityPhase,
    spec: Option<sweets_config::WindowAnimationSpec>,
    damage_id: Id,
    damage_commit: CommitCounter,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::shell) struct VisibilitySceneSample {
    pub(in crate::shell) generation: TransitionGeneration,
    pub(in crate::shell) outer: LayoutRect,
    pub(in crate::shell) geometry_outer: LayoutRect,
    pub(in crate::shell) alpha: f32,
    pub(in crate::shell) visibility: f32,
    pub(in crate::shell) scale: f64,
    pub(in crate::shell) offset: (i32, i32),
    pub(in crate::shell) effect: sweets_config::WindowAnimationType,
}

impl WindowVisibilityFade {
    /// a presentation that is fully present and held until its owner releases
    /// it: a closing window, a vacated slot cover, or a minimizing window
    pub(in crate::shell) fn new(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: Option<ResolvedVisibility>,
    ) -> Self {
        Self::held_at(generation, outer, spec, 1.0)
    }

    /// the same, held at visibility: a close taking over a shader opening
    pub(in crate::shell) fn held_at(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: Option<ResolvedVisibility>,
        visibility: f32,
    ) -> Self {
        Self::at(
            generation,
            outer,
            spec,
            f64::from(visibility.clamp(0.0, 1.0)),
            VisibilityPhase::Waiting(VisibilityDirection::Out),
        )
    }

    pub(in crate::shell) fn entering(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: ResolvedVisibility,
    ) -> Self {
        Self::travelling(generation, outer, spec, 0.0, VisibilityDirection::In)
    }

    pub(in crate::shell) fn travelling(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: ResolvedVisibility,
        from: f64,
        direction: VisibilityDirection,
    ) -> Self {
        Self::at(
            generation,
            outer,
            Some(spec),
            from,
            VisibilityPhase::Source(direction),
        )
    }

    fn at(
        generation: TransitionGeneration,
        outer: LayoutRect,
        resolved: Option<ResolvedVisibility>,
        visibility: f64,
        phase: VisibilityPhase,
    ) -> Self {
        let spec = resolved.map(ResolvedVisibility::spec);
        let direction = resolved.map_or(
            sweets_config::EDGELESS_DIRECTION,
            ResolvedVisibility::direction,
        );
        let distance = resolved.map_or(
            sweets_config::WindowAnimationDistance::resolved(0),
            ResolvedVisibility::distance,
        );
        Self {
            generation,
            outer,
            direction,
            distance,
            accepted_progress: visibility,
            transform_progress: TransformProgress::Bounded,
            accepted_scale: visibility_scale(spec, visibility),
            accepted_offset: visibility_offset(spec, direction, distance, visibility),
            pending: None,
            accepted_at: None,
            phase,
            spec,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
        }
    }

    /// transforms preserve curve travel independently of alpha
    pub(in crate::shell) fn with_transform_overshoot(mut self) -> Self {
        if matches!(
            self.effect(),
            sweets_config::WindowAnimationType::Slide | sweets_config::WindowAnimationType::Zoom
        ) {
            self.transform_progress = TransformProgress::Curve;
            self.accepted_scale = self.scale(self.accepted_progress, self.outer);
            self.accepted_offset = self.offset(self.accepted_progress);
        }
        self
    }

    pub(in crate::shell) const fn generation(&self) -> TransitionGeneration {
        self.generation
    }

    /// the last accepted curve value, before any alpha projection
    pub(in crate::shell) const fn accepted_progress(&self) -> f64 {
        self.accepted_progress
    }

    pub(in crate::shell) const fn outer(&self) -> LayoutRect {
        self.outer
    }

    pub(in crate::shell) const fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(in crate::shell) const fn is_waiting(&self) -> bool {
        matches!(self.phase, VisibilityPhase::Waiting(_))
    }

    pub(in crate::shell) fn is_waiting_for(&self, direction: VisibilityDirection) -> bool {
        matches!(self.phase, VisibilityPhase::Waiting(waiting) if waiting == direction)
    }

    pub(in crate::shell) fn hold_for(&mut self, direction: VisibilityDirection) {
        self.pending = None;
        self.phase = VisibilityPhase::Waiting(direction);
    }

    pub(in crate::shell) fn begin(&mut self, direction: VisibilityDirection) -> bool {
        if !self.is_waiting_for(direction)
            || !self
                .spec
                .is_some_and(|spec| spec.enabled() && !spec.duration().is_zero())
        {
            return false;
        }
        self.phase = VisibilityPhase::Source(direction);
        true
    }

    pub(in crate::shell) fn disable(&mut self) {
        self.spec = None;
    }

    pub(in crate::shell) fn prepare(&mut self, sampled_at: Duration) -> bool {
        if self
            .pending
            .is_some_and(|sample| sampled_at <= sample.frame.sampled_at())
        {
            return false;
        }
        // a rebased or bypassing clock can predict a time behind the pose on
        // screen. Holding that pose keeps this frame's demand, where refusing
        // it would end a layer or opening fade's redraw chain mid-travel
        let sampled_at = self
            .accepted_at
            .map_or(sampled_at, |accepted| sampled_at.max(accepted));
        let (progress, endpoint) = match self.phase {
            VisibilityPhase::Waiting(_) => return false,
            // the source frame is the exact sample already on screen, so an
            // interrupted transition reverses without a visible jump
            VisibilityPhase::Source(_) => (self.accepted_progress, false),
            VisibilityPhase::Running {
                timeline,
                direction,
                ..
            } => (
                match self.transform_progress {
                    TransformProgress::Curve => timeline.value(sampled_at),
                    TransformProgress::Bounded => timeline.bounded_value(sampled_at),
                }
                .unwrap_or_else(|_| direction.endpoint()),
                timeline.is_done(sampled_at),
            ),
        };
        let progress = match self.transform_progress {
            TransformProgress::Curve => progress,
            TransformProgress::Bounded => f64::from(progress.clamp(0.0, 1.0) as f32),
        };
        self.damage_commit.increment();
        self.pending = Some(PendingVisibilitySample {
            frame: AnimationFrameSample::new(self.generation, sampled_at),
            progress,
            scale: self.scale(progress, self.outer),
            offset: self.offset(progress),
            endpoint,
        });
        true
    }

    pub(in crate::shell) fn accept(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        if pending.frame.generation() != self.generation {
            return false;
        }
        self.accepted_progress = pending.progress;
        self.accepted_scale = pending.scale;
        self.accepted_offset = pending.offset;
        self.accepted_at = Some(pending.frame.sampled_at());
        let direction = match self.phase {
            VisibilityPhase::Waiting(_) => return false,
            VisibilityPhase::Running { direction, .. } if pending.endpoint => {
                self.settle_at(direction);
                return true;
            }
            VisibilityPhase::Running { .. } => return false,
            VisibilityPhase::Source(direction) => direction,
        };
        if !self.start_travel(direction, pending.frame.sampled_at()) {
            // nothing can carry this transition, so it is already at its
            // endpoint and its owner may retire it
            self.settle_at(direction);
            return true;
        }
        false
    }

    fn start_travel(&mut self, direction: VisibilityDirection, start: Duration) -> bool {
        let Some(timeline) = self.timeline(direction, start) else {
            return false;
        };
        self.phase = VisibilityPhase::Running {
            timeline,
            direction,
        };
        true
    }

    /// the timeline for the remaining travel at the configured pace
    fn timeline(&self, direction: VisibilityDirection, start: Duration) -> Option<Timeline> {
        let source = self.accepted_progress;
        self.spec.and_then(|spec| {
            Timeline::from_config(true, source, direction.endpoint(), start, spec.animation())
                .ok()
                .flatten()
        })
    }

    fn settle_at(&mut self, direction: VisibilityDirection) {
        let endpoint = direction.endpoint();
        self.accepted_progress = endpoint;
        self.accepted_scale = visibility_scale(self.spec, endpoint);
        self.accepted_offset =
            visibility_offset(self.spec, self.direction, self.distance, endpoint);
    }

    /// the sample to draw: the one in flight, or the last accepted one
    pub(in crate::shell) fn scene_sample(&self) -> VisibilitySceneSample {
        let (alpha, scale, offset) = self.pending.map_or(
            (
                self.accepted_progress.clamp(0.0, 1.0) as f32,
                self.accepted_scale,
                self.accepted_offset,
            ),
            |pending| {
                (
                    pending.progress.clamp(0.0, 1.0) as f32,
                    pending.scale,
                    pending.offset,
                )
            },
        );
        self.sample(alpha, scale, offset)
    }

    pub(in crate::shell) fn visibility(&self, scene: bool) -> f32 {
        if scene {
            self.pending
                .map_or(self.accepted_progress, |pending| pending.progress)
                .clamp(0.0, 1.0) as f32
        } else {
            self.accepted_progress.clamp(0.0, 1.0) as f32
        }
    }

    pub(in crate::shell) fn accepted_sample(&self) -> VisibilitySceneSample {
        self.sample(
            self.accepted_progress.clamp(0.0, 1.0) as f32,
            self.accepted_scale,
            self.accepted_offset,
        )
    }

    pub(in crate::shell) const fn is_materialized(&self) -> bool {
        self.accepted_at.is_some()
    }

    pub(in crate::shell) fn effect(&self) -> sweets_config::WindowAnimationType {
        self.spec
            .map_or(sweets_config::WindowAnimationType::Fade, |spec| {
                spec.effect()
            })
    }

    fn sample(&self, alpha: f32, scale: f64, offset: (i32, i32)) -> VisibilitySceneSample {
        VisibilitySceneSample {
            generation: self.generation,
            outer: self.outer,
            geometry_outer: super::motion::transform_layout_rect(
                self.outer, self.outer, scale, offset,
            )
            .unwrap_or(self.outer),
            alpha: self.spec.map_or(alpha, |spec| spec.projected_alpha(alpha)),
            visibility: alpha,
            scale,
            offset,
            effect: self.effect(),
        }
    }

    pub(in crate::shell) fn damage(&self, output_name: &str, special: bool) -> Option<SceneDamage> {
        let mut bounds = super::motion::transition_damage_bounds(
            self.outer,
            visibility_endpoint_offset(self.spec, self.direction, self.distance),
            crate::rendering::MAX_EXPANDED_RADIUS,
        );
        // Both poses matter when overshoot returns towards an endpoint. The
        // old pose must be cleared even if the new one fits the original sweep.
        if matches!(self.transform_progress, TransformProgress::Curve) {
            let pending = self.pending?;
            for (scale, offset) in [
                (self.accepted_scale, self.accepted_offset),
                (pending.scale, pending.offset),
            ] {
                let outer =
                    super::motion::transform_layout_rect(self.outer, self.outer, scale, offset)
                        .unwrap_or(self.outer);
                let expansion = (f64::from(crate::rendering::MAX_EXPANDED_RADIUS) * scale.max(1.0))
                    .ceil() as i32;
                bounds = bounds.merge(super::motion::expanded(outer, expansion));
            }
        }
        self.damage_over(bounds, output_name, special)
    }

    fn offset(&self, progress: f64) -> (i32, i32) {
        if matches!(self.transform_progress, TransformProgress::Curve)
            && self.effect() == sweets_config::WindowAnimationType::Slide
        {
            let (x, y) = self.direction.offset(self.distance);
            let interpolate = |endpoint| {
                crate::animation::interpolate_position_i32(endpoint, 0, progress).unwrap_or(0)
            };
            (interpolate(x), interpolate(y))
        } else {
            visibility_offset(self.spec, self.direction, self.distance, progress)
        }
    }

    /// group members need the positive scale guard for their own extent
    pub(in crate::shell) fn scene_scale(&self, outer: LayoutRect) -> f64 {
        self.scale(
            self.pending
                .map_or(self.accepted_progress, |pending| pending.progress),
            outer,
        )
    }

    fn scale(&self, progress: f64, outer: LayoutRect) -> f64 {
        let Some(spec) = self.spec.filter(|spec| {
            matches!(self.transform_progress, TransformProgress::Curve)
                && spec.effect() == sweets_config::WindowAnimationType::Zoom
        }) else {
            return visibility_scale(self.spec, progress);
        };
        let hidden = spec.scale().value();
        let minimum = (1.0 / f64::from(outer.size.0.min(outer.size.1).max(1))).min(hidden);
        (hidden + (1.0 - hidden) * progress).clamp(minimum, 5.0)
    }

    pub(in crate::shell) fn damage_over(
        &self,
        geometry: smithay::utils::Rectangle<i32, smithay::utils::Logical>,
        output_name: &str,
        special: bool,
    ) -> Option<SceneDamage> {
        self.pending?;
        Some(SceneDamage {
            id: self.damage_id.clone(),
            commit: self.damage_commit,
            geometry,
            output_name: output_name.to_owned(),
            exclusive_output: true,
            special,
        })
    }
}

impl crate::shell::ShellState {
    pub(in crate::shell) fn resolve_visibility(
        &self,
        spec: sweets_config::WindowAnimationSpec,
        outer: LayoutRect,
        output_name: &str,
        view: ViewId,
    ) -> ResolvedVisibility {
        let output = self.desktop.output_bounds(output_name).unwrap_or(outer);
        let work_area = self.desktop.output_work_area(output_name).unwrap_or(output);
        let tie = self.desktop.slide_tie_for_view(view).unwrap_or_default();
        let slot = self.slide_slot(view, output_name, outer);
        ResolvedVisibility::measured(spec, slot, outer, work_area, output, tie)
    }

    fn slide_slot(&self, view: ViewId, output_name: &str, outer: LayoutRect) -> LayoutRect {
        if self.desktop.output_name_for_view(view) != Some(output_name) {
            return outer;
        }
        self.desktop.target(view).unwrap_or(outer)
    }
}

fn visibility_scale(spec: Option<sweets_config::WindowAnimationSpec>, visibility: f64) -> f64 {
    spec.map_or(1.0, |spec| {
        super::motion::whole_object_scale(spec, visibility)
    })
}

fn visibility_offset(
    spec: Option<sweets_config::WindowAnimationSpec>,
    direction: sweets_config::WindowAnimationDirection,
    distance: sweets_config::WindowAnimationDistance,
    visibility: f64,
) -> (i32, i32) {
    spec.map_or((0, 0), |spec| {
        super::motion::whole_object_offset(spec, direction, distance, visibility)
    })
}

fn visibility_endpoint_offset(
    spec: Option<sweets_config::WindowAnimationSpec>,
    direction: sweets_config::WindowAnimationDirection,
    distance: sweets_config::WindowAnimationDistance,
) -> (i32, i32) {
    spec.map_or((0, 0), |spec| {
        super::motion::whole_object_endpoint_offset(spec, direction, distance)
    })
}

#[cfg(test)]
mod tests {
    use super::{VisibilityDirection, WindowVisibilityFade};
    use crate::{animation::TransitionGeneration, layout::LayoutRect};
    use std::time::Duration;

    fn spec(source: &str, body: &[u8]) -> sweets_config::WindowAnimationSpec {
        sweets_config::load_source(std::path::Path::new(source), body)
            .expect("valid animation config")
            .animations()
            .window_close()
    }

    fn fade_spec() -> sweets_config::WindowAnimationSpec {
        spec(
            "/test/close.lua",
            b"sweets.animations({ window_close = { duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
    }

    fn zoom_spec() -> sweets_config::WindowAnimationSpec {
        spec(
            "/test/close-zoom.lua",
            b"sweets.animations({ window_close = { type = 'zoom', scale = 0.8, duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
    }

    fn slide_spec(direction: &str) -> sweets_config::WindowAnimationSpec {
        let source = format!(
            "sweets.animations({{ window_close = {{ type = 'slide', direction = '{direction}', distance = 48, duration = 100, curve = {{ 0, 0, 1, 1 }} }} }})"
        );
        spec("/test/close-slide.lua", source.as_bytes())
    }

    fn outer() -> LayoutRect {
        LayoutRect::new((10, 20), (100, 80))
    }

    /// these specs all write their distance, so the measurement is inert and
    /// the object stands in for its own output
    fn resolved(spec: sweets_config::WindowAnimationSpec) -> super::ResolvedVisibility {
        super::ResolvedVisibility::measured(
            spec,
            outer(),
            outer(),
            outer(),
            outer(),
            crate::layout::SlideTie::Horizontal,
        )
    }

    fn fade(spec: sweets_config::WindowAnimationSpec) -> WindowVisibilityFade {
        WindowVisibilityFade::new(TransitionGeneration::FIRST, outer(), Some(resolved(spec)))
    }

    #[test]
    fn unsubmitted_close_sample_yields_to_the_current_frame() {
        let mut close = fade(fade_spec());
        assert!(close.begin(VisibilityDirection::Out));
        assert!(close.prepare(Duration::ZERO));
        assert!(close.prepare(Duration::from_millis(150)));
        assert_eq!(close.scene_sample().alpha, 1.0);
        assert!(!close.accept());

        assert!(close.prepare(Duration::from_millis(200)));
        assert_eq!(close.scene_sample().alpha, 0.5);
        assert_eq!(close.accepted_sample().alpha, 1.0);
        assert!(close.prepare(Duration::from_millis(300)));
        assert_eq!(close.scene_sample().alpha, 0.0);
        assert!(close.accept());
    }

    #[test]
    fn an_earlier_frame_time_holds_the_accepted_pose_instead_of_rewinding() {
        let mut close = fade(fade_spec());
        assert!(close.begin(VisibilityDirection::Out));
        assert!(close.prepare(Duration::from_millis(1000)));
        assert!(!close.accept());
        assert!(close.prepare(Duration::from_millis(1050)));
        assert!(!close.accept());
        assert_eq!(close.accepted_sample().alpha, 0.5);

        // a faster refresh after a rebase predicts 8 ms behind the last frame
        assert!(close.prepare(Duration::from_millis(1042)));
        assert_eq!(close.scene_sample().alpha, 0.5);
        assert!(!close.accept());
        assert_eq!(close.accepted_sample().alpha, 0.5);

        assert!(close.prepare(Duration::from_millis(1060)));
        assert!((close.scene_sample().alpha - 0.4).abs() < 1e-6);
    }

    #[test]
    fn an_outgoing_transition_waits_for_handoff_then_fades_from_source_to_zero() {
        let mut close = fade(fade_spec());
        assert!(!close.prepare(Duration::ZERO));
        assert!(close.begin(VisibilityDirection::Out));
        assert!(close.prepare(Duration::ZERO));
        assert_eq!(close.scene_sample().alpha, 1.0);
        assert!(!close.accept());
        assert!(close.prepare(Duration::from_millis(50)));
        assert!((close.scene_sample().alpha - 0.5).abs() < f32::EPSILON);
        assert!(!close.accept());
        assert!(close.prepare(Duration::from_millis(100)));
        assert_eq!(close.scene_sample().alpha, 0.0);
        assert!(close.accept());
    }

    #[test]
    fn zoom_uses_one_uniform_source_midpoint_and_endpoint() {
        let mut close = fade(zoom_spec());
        assert!(close.begin(VisibilityDirection::Out));
        assert!(close.prepare(Duration::ZERO));
        let source = close.scene_sample();
        assert_eq!(source.alpha, 1.0);
        assert_eq!(source.scale, 1.0);
        assert_eq!(source.geometry_outer, source.outer);
        assert!(!close.accept());

        assert!(close.prepare(Duration::from_millis(50)));
        let midpoint = close.scene_sample();
        assert!((midpoint.alpha - 0.5).abs() < f32::EPSILON);
        assert!((midpoint.scale - 0.9).abs() < f64::EPSILON);
        assert_eq!(midpoint.geometry_outer, LayoutRect::new((15, 24), (90, 72)));
        assert!(!close.accept());

        assert!(close.prepare(Duration::from_millis(100)));
        let endpoint = close.scene_sample();
        assert_eq!(endpoint.alpha, 0.0);
        assert_eq!(endpoint.scale, 0.8);
        assert_eq!(endpoint.geometry_outer, LayoutRect::new((20, 28), (80, 64)));
        assert!(close.accept());
    }

    #[test]
    fn zoom_curve_keeps_positive_scale_bounded_alpha_and_accepted_reversal() {
        let spec = spec("/test/back-zoom.lua", b"sweets.animations({ window_close = { type = 'zoom', scale = 0.8, duration = 100, curve = { 0.36, 0, 0.66, -0.56 } } })");
        let mut close = fade(spec).with_transform_overshoot();
        assert!(close.begin(VisibilityDirection::Out));
        assert!(close.prepare(Duration::ZERO));
        assert!(!close.accept());
        assert!(close.prepare(Duration::from_millis(50)));
        let pose = close.scene_sample();
        assert!((pose.scale - 1.017_480_1).abs() < 1e-6);
        assert_eq!(pose.alpha, 1.0);
        let expansion =
            (f64::from(crate::rendering::MAX_EXPANDED_RADIUS) * pose.scale).ceil() as i32;
        let expected = super::super::motion::expanded(pose.geometry_outer, expansion);
        assert!(
            close
                .damage("test", false)
                .expect("zoom damage")
                .geometry
                .contains_rect(expected)
        );
        assert!(!close.accept());
        assert!(close.prepare(Duration::from_millis(75)));
        assert!(
            close
                .damage("test", false)
                .expect("return damage")
                .geometry
                .contains_rect(expected)
        );
        close.hold_for(VisibilityDirection::In);
        assert!(close.begin(VisibilityDirection::In));
        assert!(close.prepare(Duration::from_millis(75)));
        assert_eq!(close.scene_sample().scale, pose.scale);
        assert!(!close.accept());
        assert!(close.prepare(Duration::from_millis(175)));
        assert_eq!(close.scene_sample().scale, 1.0);
        assert!(close.accept());
        // the same spec in a family outside open/close retains its old bounds
        let mut bounded = fade(spec);
        assert!(bounded.begin(VisibilityDirection::Out));
        assert!(bounded.prepare(Duration::ZERO));
        assert!(!bounded.accept());
        assert!(bounded.prepare(Duration::from_millis(50)));
        assert_eq!(bounded.scene_sample().scale, 1.0);

        let extreme = spec_from_extreme_zoom();
        let mut opening =
            WindowVisibilityFade::entering(TransitionGeneration::FIRST, outer(), resolved(extreme))
                .with_transform_overshoot();
        assert!(opening.prepare(Duration::ZERO));
        assert!(!opening.accept());
        assert!(opening.prepare(Duration::from_millis(50)));
        let tiny = opening.scene_sample();
        assert!(tiny.scale.is_finite() && tiny.scale > 0.0 && tiny.scale < 0.1);
        assert!(tiny.geometry_outer.size.0 > 0 && tiny.geometry_outer.size.1 > 0);
        assert!(tiny.geometry_outer.size.0 < outer().size.0);
        assert_eq!(tiny.alpha, 0.0);
    }

    fn spec_from_extreme_zoom() -> sweets_config::WindowAnimationSpec {
        spec("/test/extreme-zoom.lua", b"sweets.animations({ window_close = { type = 'zoom', scale = 0.1, duration = 100, curve = { 0.2, -4, 0.8, -4 } } })")
    }

    #[test]
    fn slide_translates_rigidly_to_its_hidden_endpoint() {
        let mut close = fade(slide_spec("up"));
        assert!(close.begin(VisibilityDirection::Out));
        assert!(close.prepare(Duration::ZERO));
        let source = close.scene_sample();
        assert_eq!(source.offset, (0, 0));
        assert_eq!(source.scale, 1.0);
        assert_eq!(source.geometry_outer, source.outer);
        assert!(!close.accept());

        assert!(close.prepare(Duration::from_millis(50)));
        let midpoint = close.scene_sample();
        assert_eq!(midpoint.offset, (0, -24));
        assert_eq!(midpoint.scale, 1.0);
        assert_eq!(
            midpoint.geometry_outer,
            LayoutRect::new((10, -4), (100, 80))
        );
        assert!(!close.accept());

        assert!(close.prepare(Duration::from_millis(100)));
        let endpoint = close.scene_sample();
        assert_eq!(endpoint.offset, (0, -48));
        assert_eq!(endpoint.scale, 1.0);
        assert_eq!(
            endpoint.geometry_outer,
            LayoutRect::new((10, -28), (100, 80))
        );
        assert!(close.accept());
    }

    #[test]
    fn slide_curve_keeps_travel_separate_from_alpha_and_reverses_from_accepted_pose() {
        for effect in ["slide", "slide_fade"] {
            let config = format!(
                "sweets.animations({{ window_close = {{ type = '{effect}', direction = 'right', distance = 4000, duration = 100, curve = {{ 0.34, 1.56, 0.64, 1 }} }} }})"
            );
            let spec = spec("/test/back-close.lua", config.as_bytes());
            let mut close = fade(spec).with_transform_overshoot();
            assert!(close.begin(VisibilityDirection::Out));
            assert!(close.prepare(Duration::ZERO));
            assert!(!close.accept());
            assert!(close.prepare(Duration::from_millis(50)));
            let pose = close.scene_sample();
            assert_eq!(pose.offset, (4350, 0));
            assert_eq!(pose.scale, 1.0);
            assert_eq!(pose.visibility, 0.0);
            assert_eq!(pose.alpha, if effect == "slide" { 1.0 } else { 0.0 });
            let damage = close
                .damage("test", false)
                .expect("prepared damage")
                .geometry;
            let expected = super::super::motion::expanded(
                pose.geometry_outer,
                crate::rendering::MAX_EXPANDED_RADIUS,
            );
            assert!(damage.contains_rect(expected));
            assert!(!close.accept(), "overshoot must not complete the timeline");
            assert!(close.prepare(Duration::from_millis(75)));
            // The return frame must still clear pixels from the accepted peak.
            assert!(
                close
                    .damage("test", false)
                    .expect("return damage")
                    .geometry
                    .contains_rect(expected)
            );
            close.hold_for(VisibilityDirection::In);
            assert!(close.begin(VisibilityDirection::In));
            assert!(close.prepare(Duration::from_millis(75)));
            assert_eq!(close.scene_sample().offset, pose.offset);
            assert!(!close.accept());
            assert!(close.prepare(Duration::from_millis(175)));
            assert_eq!(close.scene_sample().offset, (0, 0));
            assert!(close.accept());
            // Families that have not opted into slide travel keep the old bounds.
            let mut bounded = fade(spec);
            assert!(bounded.begin(VisibilityDirection::Out));
            assert!(bounded.prepare(Duration::ZERO));
            assert!(!bounded.accept());
            assert!(bounded.prepare(Duration::from_millis(50)));
            assert_eq!(bounded.scene_sample().offset, (4000, 0));
        }
    }

    #[test]
    fn every_slide_direction_keeps_one_rigid_pose_across_a_reversal() {
        for (direction, endpoint) in [
            ("left", (-48, 0)),
            ("right", (48, 0)),
            ("up", (0, -48)),
            ("down", (0, 48)),
        ] {
            let mut slide = fade(slide_spec(direction));
            assert!(slide.begin(VisibilityDirection::Out));
            assert!(slide.prepare(Duration::ZERO));
            assert!(!slide.accept());

            assert!(slide.prepare(Duration::from_millis(50)));
            let midpoint = slide.scene_sample();
            assert_eq!(midpoint.offset, (endpoint.0 / 2, endpoint.1 / 2));
            assert_eq!(midpoint.scale, 1.0);
            assert_eq!(
                midpoint.geometry_outer,
                LayoutRect::new((10 + endpoint.0 / 2, 20 + endpoint.1 / 2), (100, 80))
            );
            assert!(!slide.accept());

            // holding for the reverse direction must not move the image.
            slide.hold_for(VisibilityDirection::In);
            assert_eq!(slide.scene_sample().offset, midpoint.offset);
            assert!(slide.begin(VisibilityDirection::In));
            assert!(slide.prepare(Duration::from_millis(60)));
            assert_eq!(slide.scene_sample().offset, midpoint.offset);
        }
    }

    #[test]
    fn an_incoming_transition_reverses_from_the_last_accepted_sample() {
        let mut restore = fade(zoom_spec());
        assert!(restore.begin(VisibilityDirection::Out));
        assert!(restore.prepare(Duration::ZERO));
        assert!(!restore.accept());
        assert!(restore.prepare(Duration::from_millis(50)));
        assert!(!restore.accept());

        let midpoint = restore.scene_sample();

        // a reversal holds the exact midpoint, then travels to full presence
        restore.hold_for(VisibilityDirection::In);
        let held = restore.scene_sample();
        assert_eq!(held.alpha, midpoint.alpha);
        assert_eq!(held.scale, midpoint.scale);
        assert_eq!(held.offset, midpoint.offset);
        assert_eq!(held.geometry_outer, midpoint.geometry_outer);
        assert!(restore.is_waiting_for(VisibilityDirection::In));
        assert!(!restore.begin(VisibilityDirection::Out));
        assert!(restore.begin(VisibilityDirection::In));
        assert!(restore.prepare(Duration::from_millis(50)));
        let source = restore.scene_sample();
        assert_eq!(source.alpha, midpoint.alpha);
        assert_eq!(source.scale, midpoint.scale);
        assert_eq!(source.geometry_outer, midpoint.geometry_outer);
        assert!(!restore.accept());

        // halfway back doubles every component towards full presence
        assert!(restore.prepare(Duration::from_millis(100)));
        let reverse_midpoint = restore.scene_sample();
        assert!((reverse_midpoint.alpha - 0.75).abs() < f32::EPSILON);
        assert!((reverse_midpoint.scale - 0.95).abs() < f64::EPSILON);
        assert_eq!(
            reverse_midpoint.geometry_outer,
            LayoutRect::new((13, 22), (95, 76))
        );
        assert!(!restore.accept());

        assert!(restore.prepare(Duration::from_millis(150)));
        let endpoint = restore.scene_sample();
        assert_eq!(endpoint.alpha, 1.0);
        assert_eq!(endpoint.scale, 1.0);
        assert!(restore.accept());
    }

    #[test]
    fn a_cover_without_a_spec_never_animates_and_stays_held() {
        let mut cover = WindowVisibilityFade::new(
            TransitionGeneration::FIRST,
            LayoutRect::new((10, 20), (100, 80)),
            None,
        );
        assert!(!cover.begin(VisibilityDirection::Out));
        assert!(cover.is_waiting());
        assert!(!cover.prepare(Duration::ZERO));
        assert_eq!(cover.scene_sample().alpha, 1.0);
    }
}
