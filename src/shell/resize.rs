use std::time::Duration;

use smithay::utils::{Logical, Point, Rectangle};

use crate::{
    animation::{
        AnimationFrameSample, TransitionGeneration, interpolate_i32, interpolate_nonnegative_i32,
    },
    desktop::ViewId,
    layout::LayoutRect,
};

use super::{
    SceneBlur, ShellState,
    appearance::PresentedAppearance,
    effect::RetainedProtocolBlurs,
    hit_test::SceneDamage,
    motion::{GeometryMotion, MotionAccept, MotionCore},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ResizeGeometry {
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
}

impl ResizeGeometry {
    fn translated(self, offset: Point<i32, Logical>) -> Self {
        Self {
            outer: translate_rect(self.outer, offset),
            content: translate_rect(self.content, offset),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ResizeVisual {
    opacity: f32,
    radius: sweets_config::CornerRadius,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FrozenResizeContent {
    Source,
    Destination,
}

/// Which committed frame covers the interpolated content rectangle, and how the
/// rectangle has to travel for one of them always to.
///
/// A frame is cropped, never stretched, so it can only be submitted while the
/// interpolated size fits inside it. When one endpoint contains the other that
/// holds for a straight path. When one axis grows while the other shrinks
/// neither endpoint contains the whole path, and a straight line between them
/// leaves both frames short - which is why a stack window entering a master
/// area narrower than half the output used to animate not at all. Such a resize
/// travels through the componentwise minimum instead: the source frame covers
/// everything up to it and the destination frame everything after, so the two
/// candidates change over exactly once, at the midpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ResizeContentPath {
    Covering(FrozenResizeContent),
    Mixed,
}

impl ResizeContentPath {
    fn frame_at(self, progress: f64) -> FrozenResizeContent {
        match self {
            Self::Covering(frame) => frame,
            Self::Mixed if progress < 0.5 => FrozenResizeContent::Source,
            Self::Mixed => FrozenResizeContent::Destination,
        }
    }
}

impl From<PresentedAppearance> for ResizeVisual {
    fn from(appearance: PresentedAppearance) -> Self {
        Self {
            opacity: appearance.opacity(),
            radius: appearance.corner_radius(),
        }
    }
}

impl ResizeVisual {
    pub(super) fn during_opening(self, fade: f32, scale: f64) -> Self {
        let scale_radius = |radius: u16| {
            (f64::from(radius) * scale.clamp(0.0, 1.0))
                .round()
                .clamp(0.0, f64::from(u16::MAX)) as u16
        };
        Self {
            opacity: (self.opacity * fade).clamp(0.0, 1.0),
            radius: sweets_config::CornerRadius::from_corners(
                self.radius.corners().map(scale_radius),
            ),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingResizeSample {
    frame: AnimationFrameSample,
    geometry: ResizeGeometry,
    progress: f64,
    endpoint: bool,
}

pub(super) struct WindowResize {
    core: MotionCore,
    source: ResizeGeometry,
    target: ResizeGeometry,
    source_visual: ResizeVisual,
    target_visual: ResizeVisual,
    content_path: ResizeContentPath,
    accepted: ResizeGeometry,
    accepted_progress: f64,
    pending: Option<PendingResizeSample>,
    materialized: bool,
    protocol_blurs: RetainedProtocolBlurs,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ResizeSceneSample {
    pub(crate) generation: TransitionGeneration,
    pub(crate) source: ResizeGeometry,
    pub(crate) target: ResizeGeometry,
    pub(crate) geometry: ResizeGeometry,
    pub(crate) opacity: f32,
    pub(crate) radius: sweets_config::CornerRadius,
    pub(crate) frozen_content: FrozenResizeContent,
}

impl ResizeSceneSample {
    fn translated_to(self, visual: LayoutRect) -> Self {
        let offset = Point::from((
            visual
                .location
                .0
                .saturating_sub(self.geometry.outer.location.0),
            visual
                .location
                .1
                .saturating_sub(self.geometry.outer.location.1),
        ));
        Self {
            source: self.source.translated(offset),
            target: self.target.translated(offset),
            geometry: self.geometry.translated(offset),
            ..self
        }
    }
}

impl WindowResize {
    pub(super) const fn generation(&self) -> TransitionGeneration {
        self.core.generation()
    }

    pub(super) fn output_name(&self) -> &str {
        self.core.output_name()
    }

    pub(super) fn new(
        generation: TransitionGeneration,
        output_name: String,
        source: ResizeGeometry,
        target: ResizeGeometry,
        source_visual: ResizeVisual,
        target_visual: ResizeVisual,
        spec: sweets_config::AnimationSpec,
    ) -> Self {
        Self {
            core: MotionCore::new(generation, output_name, spec),
            source,
            target,
            source_visual,
            target_visual,
            content_path: resize_content_path(source, target),
            accepted: source,
            accepted_progress: 0.0,
            pending: None,
            materialized: false,
            protocol_blurs: RetainedProtocolBlurs::default(),
        }
    }

    pub(super) fn retained_protocol_blurs(&self, candidate: Vec<SceneBlur>) -> Vec<SceneBlur> {
        self.protocol_blurs.resolve(candidate)
    }

    fn prepare(&mut self, sampled_at: Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let Some((progress, endpoint)) = self.core.begin_sample(sampled_at) else {
            return false;
        };
        let geometry = if self.core.is_source_phase() {
            self.source
        } else {
            interpolate_geometry(self.source, self.target, progress, self.content_path)
                .unwrap_or(self.target)
        };
        self.pending = Some(PendingResizeSample {
            frame: self.core.frame(sampled_at),
            geometry,
            progress,
            endpoint,
        });
        true
    }

    fn accept(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        let (accepted_geometry, accepted_progress) = (pending.geometry, pending.progress);
        match self.core.accept_frame(pending.frame, pending.endpoint) {
            MotionAccept::Rejected => false,
            MotionAccept::Running => {
                self.accepted = accepted_geometry;
                self.accepted_progress = accepted_progress;
                false
            }
            MotionAccept::Endpoint => {
                self.accepted = self.target;
                self.accepted_progress = 1.0;
                true
            }
        }
    }

    fn scene_sample(&self) -> ResizeSceneSample {
        let (geometry, progress) = self
            .pending
            .map_or((self.accepted, self.accepted_progress), |sample| {
                (sample.geometry, sample.progress)
            });
        ResizeSceneSample {
            generation: self.core.generation(),
            source: self.source,
            target: self.target,
            geometry,
            opacity: interpolate_f32(
                self.source_visual.opacity,
                self.target_visual.opacity,
                progress,
            ),
            radius: interpolate_radius(
                self.source_visual.radius,
                self.target_visual.radius,
                progress,
            ),
            frozen_content: self.content_path.frame_at(progress),
        }
    }

    fn damage(&self, special: bool) -> Option<SceneDamage> {
        let pending = self.pending?;
        Some(SceneDamage {
            id: self.core.damage_id().clone(),
            commit: self.core.damage_commit(),
            geometry: union(
                self.accepted.outer,
                pending.geometry.outer,
                crate::rendering::MAX_EXPANDED_RADIUS,
            ),
            output_name: self.core.output_name().to_owned(),
            exclusive_output: false,
            special,
        })
    }

    pub(super) const fn is_source_phase(&self) -> bool {
        self.core.is_source_phase()
    }

    pub(super) fn scene_is_endpoint(&self) -> bool {
        self.pending.is_some_and(|sample| sample.endpoint)
    }

    fn mark_materialized(&mut self) -> bool {
        let changed = !self.materialized;
        self.materialized = true;
        changed
    }
}

impl ShellState {
    pub(super) fn discrete_window_resize_animation_enabled(&self) -> bool {
        let spec = self.animations.window_resize();
        self.animations.enabled() && spec.enabled() && !spec.duration().is_zero()
    }

    pub(crate) fn prepare_window_resize_frame(
        &mut self,
        output_name: &str,
        sampled_at: Duration,
    ) -> bool {
        let mut prepared = false;
        for view in &mut self.views {
            if let Some(resize) = view.motion.as_mut().and_then(GeometryMotion::as_resize_mut)
                && resize.output_name() == output_name
            {
                prepared |= resize.prepare(sampled_at);
            }
        }
        prepared
    }

    pub(crate) fn accept_window_resize_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.views.iter().any(|view| {
            view.motion
                .as_ref()
                .and_then(GeometryMotion::as_resize)
                .is_some_and(|resize| {
                    resize.output_name() == output_name && resize.pending.is_some()
                })
        });
        let completed = self
            .views
            .iter_mut()
            .filter_map(|view| {
                let resize = view.motion.as_mut()?.as_resize_mut()?;
                (resize.output_name() == output_name && resize.accept()).then_some(view.id())
            })
            .collect::<Vec<_>>();
        for id in completed {
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.motion = None;
            }
        }
        self.prune_relayout_batch();
        accepted
    }

    /// Records that the renderer has captured and presented this generation's
    /// source/destination pair. Until this fence, a newer resize transaction
    /// must not configure the same clients: doing so can replace a ready
    /// destination buffer before the renderer has taken its immutable copy.
    pub(crate) fn materialize_window_resize_frame(&mut self, output_name: &str) -> bool {
        let mut changed = false;
        for resize in self
            .views
            .iter_mut()
            .filter_map(|view| view.motion.as_mut().and_then(GeometryMotion::as_resize_mut))
            .filter(|resize| resize.output_name() == output_name)
        {
            changed |= resize.mark_materialized();
        }
        self.resume_queued_resize_transaction() || changed
    }

    pub(super) fn resize_destination_is_materialized(&self) -> bool {
        self.views
            .iter()
            .filter_map(|view| view.motion.as_ref().and_then(GeometryMotion::as_resize))
            .all(|resize| resize.materialized)
    }

    pub(crate) fn window_resize_paces_output(&self, output_name: &str) -> bool {
        self.views.iter().any(|view| {
            view.motion
                .as_ref()
                .and_then(GeometryMotion::as_resize)
                .is_some_and(|resize| resize.output_name() == output_name && !resize.core.is_held())
        })
    }

    pub(super) fn hold_window_resizes(&mut self) -> bool {
        let mut changed = false;
        for view in &mut self.views {
            if let Some(resize) = view.motion.as_mut().and_then(GeometryMotion::as_resize_mut) {
                resize.pending = None;
                resize.core.hold();
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn settle_window_resizes(&mut self) -> bool {
        // Only resizes settle here; a movement on another view keeps running.
        let mut changed = false;
        for view in &mut self.views {
            if view
                .motion
                .as_ref()
                .is_some_and(|motion| motion.as_resize().is_some())
            {
                view.motion = None;
                changed = true;
            }
        }
        self.prune_relayout_batch();
        changed
    }

    pub(super) fn resize_accepted_target(
        &self,
        id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect, &str)> {
        let resize = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .motion
            .as_ref()?
            .as_resize()?;
        Some((
            resize.accepted.outer,
            resize.accepted.content,
            resize.output_name(),
        ))
    }

    pub(super) fn resize_accepted_visual(&self, id: ViewId) -> Option<ResizeVisual> {
        let resize = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .motion
            .as_ref()?
            .as_resize()?;
        Some(ResizeVisual {
            opacity: interpolate_f32(
                resize.source_visual.opacity,
                resize.target_visual.opacity,
                resize.accepted_progress,
            ),
            radius: interpolate_radius(
                resize.source_visual.radius,
                resize.target_visual.radius,
                resize.accepted_progress,
            ),
        })
    }

    pub(super) fn resize_scene_sample(&self, id: ViewId) -> Option<ResizeSceneSample> {
        let sample = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .motion
            .as_ref()
            .and_then(GeometryMotion::as_resize)
            .map(WindowResize::scene_sample)?;
        let move_target = (self.desktop.move_overlay() == Some(id))
            .then(|| self.desktop.target(id))
            .flatten();
        Some(move_target.map_or(sample, |target| sample.translated_to(target)))
    }

    pub(super) fn resize_damage(&self, id: ViewId) -> Option<SceneDamage> {
        let view = self.views.iter().find(|view| view.id() == id)?;
        view.motion
            .as_ref()?
            .as_resize()?
            .damage(self.presented_is_special(id))
    }
}

fn interpolate_geometry(
    source: ResizeGeometry,
    target: ResizeGeometry,
    progress: f64,
    path: ResizeContentPath,
) -> Result<ResizeGeometry, crate::animation::GeometryError> {
    match path {
        ResizeContentPath::Covering(_) => Ok(ResizeGeometry {
            outer: interpolate_rect(source.outer, target.outer, progress)?,
            content: interpolate_rect(source.content, target.content, progress)?,
        }),
        ResizeContentPath::Mixed => Ok(ResizeGeometry {
            outer: interpolate_rect_through_minimum(source.outer, target.outer, progress)?,
            content: interpolate_rect_through_minimum(source.content, target.content, progress)?,
        }),
    }
}

pub(super) fn resize_content_path(
    source: ResizeGeometry,
    target: ResizeGeometry,
) -> ResizeContentPath {
    if contains_size(source.content.size, target.content.size) {
        ResizeContentPath::Covering(FrozenResizeContent::Source)
    } else if contains_size(target.content.size, source.content.size) {
        ResizeContentPath::Covering(FrozenResizeContent::Destination)
    } else {
        ResizeContentPath::Mixed
    }
}

fn contains_size(container: (i32, i32), contained: (i32, i32)) -> bool {
    container.0 >= contained.0 && container.1 >= contained.1
}

fn interpolate_rect(
    source: LayoutRect,
    target: LayoutRect,
    progress: f64,
) -> Result<LayoutRect, crate::animation::GeometryError> {
    Ok(LayoutRect::new(
        (
            interpolate_i32(source.location.0, target.location.0, progress)?,
            interpolate_i32(source.location.1, target.location.1, progress)?,
        ),
        (
            interpolate_nonnegative_i32(source.size.0, target.size.0, progress)?,
            interpolate_nonnegative_i32(source.size.1, target.size.1, progress)?,
        ),
    ))
}

/// Interpolates position straight while the size detours through the
/// componentwise minimum of the two endpoints, reaching it at the midpoint.
///
/// Both halves stay inside the endpoint whose frame is submitted for them, so
/// every pixel still comes from one complete client frame.
fn interpolate_rect_through_minimum(
    source: LayoutRect,
    target: LayoutRect,
    progress: f64,
) -> Result<LayoutRect, crate::animation::GeometryError> {
    let minimum = (
        source.size.0.min(target.size.0),
        source.size.1.min(target.size.1),
    );
    let (from, to, phase) = if progress < 0.5 {
        (source.size, minimum, progress * 2.0)
    } else {
        (minimum, target.size, progress.mul_add(2.0, -1.0))
    };
    Ok(LayoutRect::new(
        (
            interpolate_i32(source.location.0, target.location.0, progress)?,
            interpolate_i32(source.location.1, target.location.1, progress)?,
        ),
        (
            interpolate_nonnegative_i32(from.0, to.0, phase)?,
            interpolate_nonnegative_i32(from.1, to.1, phase)?,
        ),
    ))
}

fn interpolate_f32(source: f32, target: f32, progress: f64) -> f32 {
    let progress = progress.clamp(0.0, 1.0) as f32;
    (source + (target - source) * progress).clamp(0.0, 1.0)
}

fn interpolate_radius(
    source: sweets_config::CornerRadius,
    target: sweets_config::CornerRadius,
    progress: f64,
) -> sweets_config::CornerRadius {
    let source = source.corners();
    let target = target.corners();
    sweets_config::CornerRadius::from_corners(std::array::from_fn(|index| {
        interpolate_i32(i32::from(source[index]), i32::from(target[index]), progress)
            .unwrap_or(i32::from(target[index]))
            .clamp(0, i32::from(u16::MAX)) as u16
    }))
}

fn union(first: LayoutRect, second: LayoutRect, expansion: i32) -> Rectangle<i32, Logical> {
    let left = first
        .location
        .0
        .min(second.location.0)
        .saturating_sub(expansion);
    let top = first
        .location
        .1
        .min(second.location.1)
        .saturating_sub(expansion);
    let right = first
        .location
        .0
        .saturating_add(first.size.0)
        .max(second.location.0.saturating_add(second.size.0))
        .saturating_add(expansion);
    let bottom = first
        .location
        .1
        .saturating_add(first.size.1)
        .max(second.location.1.saturating_add(second.size.1))
        .saturating_add(expansion);
    Rectangle::new(
        (left, top).into(),
        (right.saturating_sub(left), bottom.saturating_sub(top)).into(),
    )
}

fn translate_rect(rect: LayoutRect, offset: Point<i32, Logical>) -> LayoutRect {
    LayoutRect::new(
        (
            rect.location.0.saturating_add(offset.x),
            rect.location.1.saturating_add(offset.y),
        ),
        rect.size,
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        FrozenResizeContent, ResizeContentPath, ResizeGeometry, ResizeVisual, WindowResize,
        interpolate_geometry, interpolate_radius, resize_content_path,
    };
    use crate::{
        animation::TransitionGeneration, layout::LayoutRect, shell::appearance::PresentedAppearance,
    };

    fn spec() -> sweets_config::AnimationSpec {
        let source = b"sweets.animations({ enabled = true, window_resize = { duration = 100, curve = { 0, 0, 1, 1 } } })";
        sweets_config::load_source(std::path::Path::new("/test/resize.lua"), source)
            .expect("valid animation config")
            .animations()
            .window_resize()
    }

    fn geometry(location: (i32, i32), outer: (i32, i32), content: (i32, i32)) -> ResizeGeometry {
        ResizeGeometry {
            outer: LayoutRect::new(location, outer),
            content: LayoutRect::new((location.0 + 4, location.1 + 4), content),
        }
    }

    #[test]
    fn interrupted_opening_visual_preserves_accepted_alpha_and_uniform_radius_scale() {
        let visual = ResizeVisual {
            opacity: 0.8,
            radius: sweets_config::CornerRadius::from_corners([20, 16, 12, 8]),
        }
        .during_opening(0.5, 0.5);

        assert!((visual.opacity - 0.4).abs() < f32::EPSILON);
        assert_eq!(visual.radius.corners(), [10, 8, 6, 4]);
    }

    #[test]
    fn first_frame_is_source_and_endpoint_is_exact() {
        let source = geometry((10, 20), (208, 158), (200, 150));
        let target = geometry((40, 50), (408, 308), (400, 300));
        let appearance = PresentedAppearance::new(
            Default::default(),
            sweets_config::BlurConfig::default(),
            0,
            sweets_config::CornerRadius::uniform(24),
        );
        let mut resize = WindowResize::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            source,
            target,
            appearance.into(),
            appearance.into(),
            spec(),
        );
        resize.prepare(Duration::ZERO);
        assert_eq!(resize.scene_sample().geometry, source);
        assert!(!resize.accept());
        resize.prepare(Duration::from_millis(100));
        assert_eq!(resize.scene_sample().geometry, target);
        assert!(resize.accept());
    }

    #[test]
    fn destination_materialization_is_a_one_way_first_frame_fence() {
        let source = geometry((10, 20), (208, 158), (200, 150));
        let target = geometry((40, 50), (408, 308), (400, 300));
        let appearance = PresentedAppearance::new(
            Default::default(),
            sweets_config::BlurConfig::default(),
            0,
            sweets_config::CornerRadius::uniform(24),
        );
        let mut resize = WindowResize::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            source,
            target,
            appearance.into(),
            appearance.into(),
            spec(),
        );

        assert!(!resize.materialized);
        assert!(resize.mark_materialized());
        assert!(resize.materialized);
        assert!(!resize.mark_materialized());
    }

    #[test]
    fn held_resize_snapshot_follows_grab_without_waiting_for_its_endpoint() {
        let source = geometry((10, 20), (208, 158), (200, 150));
        let target = geometry((40, 50), (408, 308), (400, 300));
        let appearance = PresentedAppearance::new(
            Default::default(),
            sweets_config::BlurConfig::default(),
            0,
            sweets_config::CornerRadius::uniform(24),
        );
        let mut resize = WindowResize::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            source,
            target,
            appearance.into(),
            appearance.into(),
            spec(),
        );
        resize.prepare(Duration::ZERO);
        assert!(!resize.accept());
        resize.prepare(Duration::from_millis(40));
        assert!(!resize.accept());
        assert!(resize.mark_materialized());
        resize.core.hold();
        let accepted = resize.scene_sample();
        assert_ne!(accepted.geometry, target);

        let visual = LayoutRect::new((300, 240), accepted.geometry.outer.size);
        let moved = accepted.translated_to(visual);
        let offset = (
            visual.location.0 - accepted.geometry.outer.location.0,
            visual.location.1 - accepted.geometry.outer.location.1,
        );

        assert_eq!(moved.geometry.outer, visual);
        assert_eq!(
            moved.geometry.content.location,
            (
                accepted.geometry.content.location.0 + offset.0,
                accepted.geometry.content.location.1 + offset.1,
            )
        );
        assert_eq!(
            moved.source.outer.location,
            (
                accepted.source.outer.location.0 + offset.0,
                accepted.source.outer.location.1 + offset.1,
            )
        );
        assert_eq!(
            moved.target.outer.location,
            (
                accepted.target.outer.location.0 + offset.0,
                accepted.target.outer.location.1 + offset.1,
            )
        );
        assert!(resize.materialized);
    }

    #[test]
    fn mixed_axis_geometry_and_radii_are_bounded() {
        let source = geometry((100, 80), (408, 208), (400, 200));
        let target = geometry((20, 120), (208, 408), (200, 400));
        let path = resize_content_path(source, target);
        let middle = interpolate_geometry(source, target, 0.5, path).expect("valid interpolation");
        // The midpoint is the componentwise minimum, not the average: the
        // averaged rectangle is wider and taller than both client frames.
        assert_eq!(middle.outer, LayoutRect::new((60, 100), (208, 208)));
        assert_eq!(middle.content, LayoutRect::new((64, 104), (200, 200)));
        assert_eq!(
            interpolate_radius(
                sweets_config::CornerRadius::from_corners([0, 10, 20, 30]),
                sweets_config::CornerRadius::from_corners([40, 30, 20, 10]),
                0.5,
            )
            .corners(),
            [20, 20, 20, 20]
        );
    }

    #[test]
    fn covering_endpoint_is_selected_and_a_mixed_axis_detours_through_the_minimum() {
        let source = geometry((10, 20), (208, 158), (200, 150));
        let translated = geometry((40, 70), (208, 158), (200, 150));
        assert_eq!(
            resize_content_path(source, translated),
            ResizeContentPath::Covering(FrozenResizeContent::Source)
        );

        let grown = geometry((40, 70), (408, 308), (400, 300));
        assert_eq!(
            resize_content_path(source, grown),
            ResizeContentPath::Covering(FrozenResizeContent::Destination)
        );
        assert_eq!(
            resize_content_path(grown, source),
            ResizeContentPath::Covering(FrozenResizeContent::Source)
        );

        // One axis grows while the other shrinks: a stack window entering a
        // master area narrower than half the output. Neither endpoint contains
        // the straight path, so it detours and the frames change over once.
        let mixed = geometry((40, 70), (408, 108), (400, 100));
        let path = resize_content_path(source, mixed);
        assert_eq!(path, ResizeContentPath::Mixed);
        assert_eq!(path.frame_at(0.0), FrozenResizeContent::Source);
        assert_eq!(path.frame_at(0.49), FrozenResizeContent::Source);
        assert_eq!(path.frame_at(0.5), FrozenResizeContent::Destination);
        assert_eq!(path.frame_at(1.0), FrozenResizeContent::Destination);
    }

    #[test]
    fn a_mixed_axis_path_stays_inside_the_frame_it_submits() {
        let source = geometry((10, 20), (208, 158), (200, 150));
        let target = geometry((40, 70), (408, 108), (400, 100));
        let path = resize_content_path(source, target);

        for step in 0..=20 {
            let progress = f64::from(step) / 20.0;
            let sample = interpolate_geometry(source, target, progress, path)
                .expect("mixed-axis interpolation stays in range");
            let frame = match path.frame_at(progress) {
                FrozenResizeContent::Source => source,
                FrozenResizeContent::Destination => target,
            };
            assert!(
                sample.content.size.0 <= frame.content.size.0
                    && sample.content.size.1 <= frame.content.size.1,
                "progress {progress} left {:?} outside {:?}",
                sample.content.size,
                frame.content.size
            );
        }

        // The detour reaches the componentwise minimum exactly at the midpoint.
        let middle = interpolate_geometry(source, target, 0.5, path)
            .expect("mixed-axis interpolation stays in range");
        assert_eq!(middle.content.size, (200, 100));
    }

    #[test]
    fn batch_members_share_source_progress_and_interruption_samples() {
        let first_source = geometry((10, 20), (208, 158), (200, 150));
        let first_target = geometry((40, 60), (408, 308), (400, 300));
        let second_source = geometry((500, 20), (408, 308), (400, 300));
        let second_target = geometry((300, 60), (208, 158), (200, 150));
        let appearance = PresentedAppearance::new(
            Default::default(),
            sweets_config::BlurConfig::default(),
            0,
            sweets_config::CornerRadius::uniform(24),
        );
        let visual = appearance.into();
        let generation = TransitionGeneration::FIRST;
        let mut first = WindowResize::new(
            generation,
            "test".to_owned(),
            first_source,
            first_target,
            visual,
            visual,
            spec(),
        );
        let mut second = WindowResize::new(
            generation,
            "test".to_owned(),
            second_source,
            second_target,
            visual,
            visual,
            spec(),
        );

        for resize in [&mut first, &mut second] {
            assert!(resize.prepare(Duration::ZERO));
            assert!(!resize.accept());
            assert!(resize.prepare(Duration::from_millis(40)));
        }
        let first_progress = first.pending.expect("first pending sample").progress;
        let second_progress = second.pending.expect("second pending sample").progress;
        assert_eq!(first_progress, second_progress);
        assert!((first_progress - 0.4).abs() < 0.000_001);
        assert!(!first.accept());
        assert!(!second.accept());

        let first_accepted = first.accepted;
        let second_accepted = second.accepted;
        let next_generation = generation.next();
        let mut first_reverse = WindowResize::new(
            next_generation,
            "test".to_owned(),
            first_accepted,
            first_source,
            visual,
            visual,
            spec(),
        );
        let mut second_reverse = WindowResize::new(
            next_generation,
            "test".to_owned(),
            second_accepted,
            second_source,
            visual,
            visual,
            spec(),
        );
        assert!(first_reverse.prepare(Duration::from_millis(41)));
        assert!(second_reverse.prepare(Duration::from_millis(41)));
        assert_eq!(first_reverse.scene_sample().geometry, first_accepted);
        assert_eq!(second_reverse.scene_sample().geometry, second_accepted);
    }
}
