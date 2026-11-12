use std::time::Duration;

use smithay::utils::{Logical, Point, Rectangle};

use crate::{
    animation::{AnimationFrameSample, TransitionGeneration, interpolate_i32},
    desktop::ViewId,
    layout::LayoutRect,
};

use super::motion::{
    GeometryMotion, MotionAccept, MotionCore, MotionSample, transform_layout_rect,
};

use crate::shell::{
    SceneBlur, ShellState, appearance::PresentedAppearance,
    appearance::effect::RetainedProtocolBlurs, hit_test::SceneDamage,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) struct ResizeGeometry {
    pub(in crate::shell) outer: LayoutRect,
    pub(in crate::shell) content: LayoutRect,
}

impl ResizeGeometry {
    /// `outer` carrying `insets`, falling back to `fallback` when they leave
    /// no room for a content rectangle.
    fn from_insets(outer: LayoutRect, insets: ContentInsets, fallback: LayoutRect) -> Self {
        Self {
            outer,
            content: insets.inside(outer).unwrap_or(fallback),
        }
    }

    fn translated(self, offset: Point<i32, Logical>) -> Self {
        Self {
            outer: translate_rect(self.outer, offset),
            content: translate_rect(self.content, offset),
        }
    }
}

/// a content rectangle's distance from each edge of its outer rectangle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ContentInsets {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl ContentInsets {
    fn of(geometry: ResizeGeometry) -> Option<Self> {
        let (outer, content) = (geometry.outer, geometry.content);
        let far = |location: i32, size: i32| location.checked_add(size);
        Some(Self {
            left: content.location.0.checked_sub(outer.location.0)?,
            top: content.location.1.checked_sub(outer.location.1)?,
            right: far(outer.location.0, outer.size.0)?
                .checked_sub(far(content.location.0, content.size.0)?)?,
            bottom: far(outer.location.1, outer.size.1)?
                .checked_sub(far(content.location.1, content.size.1)?)?,
        })
    }

    fn map(self, transform: impl Fn(i32) -> i32) -> Self {
        Self {
            left: transform(self.left),
            top: transform(self.top),
            right: transform(self.right),
            bottom: transform(self.bottom),
        }
    }

    fn scaled(self, scale: f64) -> Self {
        self.map(|inset| (f64::from(inset) * scale).round() as i32)
    }

    fn interpolated(self, target: Self, progress: f64) -> Self {
        let progress = progress.clamp(0.0, 1.0);
        let lerp = |from: i32, to: i32| {
            f64::from(to)
                .mul_add(progress, f64::from(from) * (1.0 - progress))
                .round() as i32
        };
        Self {
            left: lerp(self.left, target.left),
            top: lerp(self.top, target.top),
            right: lerp(self.right, target.right),
            bottom: lerp(self.bottom, target.bottom),
        }
    }

    /// the content rectangle these insets describe inside `outer`, or None
    /// when they leave no room for one.
    fn inside(self, outer: LayoutRect) -> Option<LayoutRect> {
        let width = outer
            .size
            .0
            .checked_sub(self.left.checked_add(self.right)?)?;
        let height = outer
            .size
            .1
            .checked_sub(self.top.checked_add(self.bottom)?)?;
        (width > 0 && height > 0).then(|| {
            LayoutRect::new(
                (
                    outer.location.0.saturating_add(self.left),
                    outer.location.1.saturating_add(self.top),
                ),
                (width, height),
            )
        })
    }
}

/// one end of a resize: where the window's slot is and how it looks there
#[derive(Clone, Copy, Debug)]
pub(in crate::shell) struct ResizeEnd {
    pub(in crate::shell) geometry: ResizeGeometry,
    pub(in crate::shell) visual: ResizeVisual,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::shell) struct ResizeVisual {
    fade: f32,
    tab_alpha: f32,
    radius: sweets_config::CornerRadius,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FrozenResizeContent {
    Source,
    Destination,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum ResizeContentPath {
    Covering(FrozenResizeContent),
    Mixed(MixedChangeover),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) struct MixedChangeover {
    shrink: u32,
    grow: u32,
}

impl MixedChangeover {
    fn of(source: (i32, i32), target: (i32, i32)) -> Self {
        let delta =
            |from: i32, to: i32| u32::try_from(i64::from(from) - i64::from(to)).unwrap_or(0);
        if source.0 > target.0 {
            Self {
                shrink: delta(source.0, target.0),
                grow: delta(target.1, source.1),
            }
        } else {
            Self {
                shrink: delta(source.1, target.1),
                grow: delta(target.0, source.0),
            }
        }
    }

    /// how far behind a straight path each axis is at the changeover
    fn shortfall(self) -> i32 {
        let (shrink, grow) = (f64::from(self.shrink), f64::from(self.grow));
        let total = shrink + grow;
        if total <= 0.0 {
            return 0;
        }
        (shrink * grow / total).ceil() as i32
    }

    /// the progress at which both axes are equally far behind a straight path
    fn progress(self) -> f64 {
        let total = f64::from(self.shrink) + f64::from(self.grow);
        if total <= 0.0 {
            return 0.5;
        }
        // never quite 0 or 1, which would divide one of the halves by nothing
        (f64::from(self.shrink) / total).clamp(0.001, 0.999)
    }
}

impl ResizeContentPath {
    fn frame_at(self, progress: f64) -> FrozenResizeContent {
        match self {
            Self::Covering(frame) => frame,
            Self::Mixed(changeover) if progress < changeover.progress() => {
                FrozenResizeContent::Source
            }
            Self::Mixed(_) => FrozenResizeContent::Destination,
        }
    }

    /// the largest edge extension this path legitimately needs
    pub(in crate::shell) fn edge_extension(self) -> i32 {
        match self {
            Self::Covering(_) => 0,
            Self::Mixed(changeover) => changeover.shortfall(),
        }
    }

    /// true when the source frame is submitted somewhere along this path
    const fn samples_source_frame(self) -> bool {
        !matches!(self, Self::Covering(FrozenResizeContent::Destination))
    }
}

impl From<PresentedAppearance> for ResizeVisual {
    fn from(appearance: PresentedAppearance) -> Self {
        Self {
            fade: 1.0,
            tab_alpha: 1.0,
            radius: appearance.corner_radius(),
        }
    }
}

impl ResizeVisual {
    pub(in crate::shell) fn with_fade(mut self, fade: f32) -> Self {
        self.fade = fade;
        self
    }
    pub(in crate::shell) fn with_tab_bar(mut self, present: bool) -> Self {
        self.tab_alpha = f32::from(present);
        self
    }
    pub(in crate::shell) fn during_opening(self, fade: f32, scale: f64) -> Self {
        let scale_radius = |radius: u16| {
            (f64::from(radius) * scale)
                .round()
                .clamp(0.0, f64::from(u16::MAX)) as u16
        };
        Self {
            fade: (self.fade * fade).clamp(0.0, 1.0),
            tab_alpha: self.tab_alpha,
            radius: sweets_config::CornerRadius::from_corners(
                self.radius.corners().map(scale_radius),
            ),
        }
    }
}

/// what is left of an opening this resize took over
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::shell) struct ResizeResidual {
    scale: f64,
    offset: (i32, i32),
}

impl ResizeResidual {
    pub(in crate::shell) const fn new(scale: f64, offset: (i32, i32)) -> Self {
        Self { scale, offset }
    }

    /// true when this residual draws the window where its slot already is, so
    /// nothing downstream has to treat the resize as transformed
    pub(in crate::shell) fn is_identity(self) -> bool {
        (self.scale - 1.0).abs() < f64::EPSILON && self.offset == (0, 0)
    }

    /// this residual decayed toward identity by progress
    fn at(self, progress: f64) -> Self {
        let progress = progress.clamp(0.0, 1.0);
        Self {
            scale: self.scale + (1.0 - self.scale) * progress,
            offset: (
                interpolate_i32(self.offset.0, 0, progress).unwrap_or(0),
                interpolate_i32(self.offset.1, 0, progress).unwrap_or(0),
            ),
        }
    }

    /// geometry drawn as one whole object, scaled about its own outer rect
    pub(in crate::shell) fn applied(self, geometry: ResizeGeometry) -> ResizeGeometry {
        if self.is_identity() {
            return geometry;
        }
        let (Some(outer), Some(insets)) = (
            transform_layout_rect(geometry.outer, geometry.outer, self.scale, self.offset),
            ContentInsets::of(geometry),
        ) else {
            return geometry;
        };
        ResizeGeometry::from_insets(outer, insets.scaled(self.scale), outer)
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingResizeSample {
    frame: Option<AnimationFrameSample>,
    geometry: ResizeGeometry,
    progress: f64,
    endpoint: bool,
}

pub(in crate::shell) struct WindowResize {
    core: MotionCore,
    source: ResizeGeometry,
    target: ResizeGeometry,
    source_visual: ResizeVisual,
    target_visual: ResizeVisual,
    content_path: ResizeContentPath,
    outgoing_tabs: Option<Box<crate::desktop::TabBar>>,
    tab_visibility: Option<super::visibility::VisibilityDirection>,
    residual: Option<ResizeResidual>,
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
    pub(crate) drawn: ResizeGeometry,
    pub(crate) opacity: f32,
    pub(crate) tab_alpha: f32,
    pub(crate) visibility: f32,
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
            drawn: self.drawn.translated(offset),
            ..self
        }
    }
}

impl WindowResize {
    /// The renderer retained this exact accepted crop before releasing a queued round.
    pub(in crate::shell) fn retains_source_content(&self, content: LayoutRect) -> bool {
        self.materialized && self.accepted.content == content
    }

    pub(in crate::shell) fn with_outgoing_tabs(
        mut self,
        tabs: Option<crate::desktop::TabBar>,
    ) -> Self {
        self.outgoing_tabs = tabs.map(Box::new);
        self
    }

    pub(in crate::shell) fn outgoing_tabs(&self) -> Option<&crate::desktop::TabBar> {
        self.outgoing_tabs.as_deref()
    }

    pub(in crate::shell) fn replace_outgoing_tab_paints(
        &mut self,
        config: &sweets_config::TabsConfig,
    ) {
        if let Some(tabs) = &mut self.outgoing_tabs {
            tabs.config = config.clone();
        }
    }

    pub(in crate::shell) fn with_tab_visibility(
        mut self,
        visibility: Option<super::visibility::VisibilityDirection>,
    ) -> Self {
        if visibility == Some(super::visibility::VisibilityDirection::In)
            && self.source_visual.fade == 0.0
            && self.source.content.size == self.target.content.size
        {
            self.content_path = ResizeContentPath::Covering(FrozenResizeContent::Destination);
        }
        self.tab_visibility = visibility;
        self
    }

    pub(in crate::shell) fn tab_visibility(
        &self,
    ) -> Option<super::visibility::VisibilityDirection> {
        self.tab_visibility
    }

    pub(in crate::shell) const fn generation(&self) -> TransitionGeneration {
        self.core.generation()
    }

    pub(in crate::shell) fn output_name(&self) -> &str {
        self.core.output_name()
    }

    /// the output this is currently presented on
    pub(in crate::shell) fn pacing_output(&self) -> &str {
        self.core.pacing_output()
    }

    /// true while this resize is drawn on output_name
    pub(in crate::shell) fn draws_on(&self, output_name: &str) -> bool {
        self.core
            .outputs()
            .draw_on(self.core.output_name(), output_name)
    }

    /// true while this resize may only be drawn on its own output
    pub(in crate::shell) const fn exclusive_output(&self) -> bool {
        self.core.exclusive_output()
    }

    /// which outputs this resize owns while it runs
    pub(in crate::shell) fn outputs(&self) -> &super::motion::MotionOutputs {
        self.core.outputs()
    }

    pub(in crate::shell) fn with_outputs(mut self, outputs: super::motion::MotionOutputs) -> Self {
        self.core.set_outputs(outputs);
        self
    }

    pub(in crate::shell) fn update_pacing_output(
        &mut self,
        source_area: i64,
        destination_area: i64,
    ) {
        self.core
            .update_pacing_output(source_area, destination_area);
    }

    pub(in crate::shell) fn paced_by(&self, output_name: &str) -> bool {
        self.core.paced_by(output_name)
    }

    pub(in crate::shell) const fn is_coordinated_relayout(&self) -> bool {
        self.core.is_coordinated_relayout()
    }

    #[cfg(test)]
    pub(in crate::shell) fn new(
        generation: TransitionGeneration,
        output_name: String,
        source: ResizeEnd,
        target: ResizeEnd,
        residual: Option<ResizeResidual>,
        spec: sweets_config::AnimationSpec,
    ) -> Self {
        Self::with_core(
            MotionCore::new(generation, output_name, spec),
            source,
            target,
            residual,
        )
    }

    pub(in crate::shell) fn participant(
        generation: TransitionGeneration,
        output_name: String,
        source: ResizeEnd,
        target: ResizeEnd,
        residual: Option<ResizeResidual>,
    ) -> Self {
        Self::with_core(
            MotionCore::participant(generation, output_name),
            source,
            target,
            residual,
        )
    }

    fn with_core(
        core: MotionCore,
        source: ResizeEnd,
        target: ResizeEnd,
        residual: Option<ResizeResidual>,
    ) -> Self {
        let (source, source_visual) = (source.geometry, source.visual);
        let (target, target_visual) = (target.geometry, target.visual);
        Self {
            core,
            source,
            target,
            source_visual,
            target_visual,
            content_path: resize_content_path(source, target),
            outgoing_tabs: None,
            tab_visibility: None,
            residual: residual.filter(|residual| !residual.is_identity()),
            accepted: source,
            accepted_progress: 0.0,
            pending: None,
            materialized: false,
            protocol_blurs: RetainedProtocolBlurs::default(),
        }
    }

    pub(in crate::shell) fn retained_protocol_blurs(
        &self,
        candidate: Vec<SceneBlur>,
        live_alpha: Option<f32>,
    ) -> Vec<SceneBlur> {
        self.protocol_blurs.resolve(candidate, live_alpha)
    }

    pub(in crate::shell) fn prepare(&mut self, sampled_at: Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let Some((progress, endpoint)) = self.core.begin_sample(sampled_at) else {
            return false;
        };
        let geometry = if self.core.is_source_phase() {
            self.source
        } else {
            interpolate_geometry(self.source, self.target, progress).unwrap_or(self.target)
        };
        self.pending = Some(PendingResizeSample {
            frame: Some(self.core.frame(sampled_at)),
            geometry,
            progress,
            endpoint,
        });
        true
    }

    pub(in crate::shell) fn prepare_shared(&mut self, sample: MotionSample) -> bool {
        if !self.is_coordinated_relayout() {
            return false;
        }
        let progress = sample.bounded_progress();
        let geometry = if sample.is_source() {
            self.source
        } else {
            interpolate_geometry(self.source, self.target, progress).unwrap_or(self.target)
        };
        self.core.prepare_shared();
        self.pending = Some(PendingResizeSample {
            frame: None,
            geometry,
            progress,
            endpoint: sample.is_endpoint(),
        });
        true
    }

    pub(in crate::shell) fn accept(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        let (accepted_geometry, accepted_progress) = (pending.geometry, pending.progress);
        let Some(frame) = pending.frame else {
            return false;
        };
        match self.core.accept_frame(frame, pending.endpoint) {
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

    pub(in crate::shell) fn accept_shared(&mut self, accepted: MotionAccept) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        match accepted {
            MotionAccept::Rejected => false,
            MotionAccept::Running => {
                self.accepted = pending.geometry;
                self.accepted_progress = pending.progress;
                false
            }
            MotionAccept::Endpoint => {
                self.accepted = self.target;
                self.accepted_progress = 1.0;
                true
            }
        }
    }

    pub(in crate::shell) fn clear_pending(&mut self) {
        self.pending = None;
    }

    pub(in crate::shell) const fn has_pending_sample(&self) -> bool {
        self.pending.is_some()
    }

    /// this resize's residual decayed to progress, if it still has one
    fn residual_at(&self, progress: f64) -> Option<ResizeResidual> {
        self.residual
            .map(|residual| residual.at(progress))
            .filter(|residual| !residual.is_identity())
    }

    /// where geometry is drawn at progress
    fn drawn_at(&self, geometry: ResizeGeometry, progress: f64) -> ResizeGeometry {
        self.residual_at(progress)
            .map_or(geometry, |residual| residual.applied(geometry))
    }

    pub(in crate::shell) const fn target_presentation(&self) -> (LayoutRect, LayoutRect) {
        (self.target.outer, self.target.content)
    }

    pub(in crate::shell) fn accepted_presentation(&self) -> (LayoutRect, LayoutRect) {
        let drawn = self.drawn_at(self.accepted, self.accepted_progress);
        (drawn.outer, drawn.content)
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
            drawn: self.drawn_at(geometry, progress),
            opacity: interpolate_f32(self.source_visual.fade, self.target_visual.fade, progress),
            visibility: interpolate_f32(self.source_visual.fade, self.target_visual.fade, progress),
            tab_alpha: interpolate_f32(
                self.source_visual.tab_alpha,
                self.target_visual.tab_alpha,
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
        // a residual slide can put the drawn object outside the slot being
        // interpolated, so the swept region covers both rectangles at both
        // ends rather than the slots alone
        let swept = union(
            self.accepted.outer,
            pending.geometry.outer,
            crate::rendering::MAX_EXPANDED_RADIUS,
        );
        let drawn = self.residual.map(|residual| {
            // An overshooting opening can leave effects larger than the slot.
            let expansion = (f64::from(crate::rendering::MAX_EXPANDED_RADIUS)
                * residual.scale.max(1.0))
            .ceil() as i32;
            union(
                self.drawn_at(self.accepted, self.accepted_progress).outer,
                self.drawn_at(pending.geometry, pending.progress).outer,
                expansion,
            )
        });
        Some(SceneDamage {
            id: self.core.damage_id().clone(),
            commit: self.core.damage_commit(),
            geometry: drawn.map_or(swept, |drawn| union_rectangles(swept, drawn)),
            output_name: self.core.output_name().to_owned(),
            exclusive_output: self.core.exclusive_output(),
            special,
        })
    }

    pub(in crate::shell) fn scene_is_endpoint(&self) -> bool {
        self.pending.is_some_and(|sample| sample.endpoint)
    }

    /// gives this resize back to its own clock
    pub(in crate::shell) fn resume(&mut self) -> bool {
        self.core.resume()
    }

    fn accepted_residual(&self) -> Option<ResizeResidual> {
        self.residual_at(self.accepted_progress)
    }

    fn mark_materialized(&mut self) -> bool {
        let changed = !self.materialized;
        self.materialized = true;
        changed
    }
}

impl ShellState {
    pub(in crate::shell) fn geometry_animation_enabled(&self) -> bool {
        let spec = self.animations.window_move();
        self.window_animations_enabled() && spec.enabled() && !spec.duration().is_zero()
    }

    pub(crate) fn prepare_window_resize_frame(
        &mut self,
        output_name: &str,
        sampled_at: Duration,
    ) -> bool {
        let mut prepared = false;
        for view in &mut self.views {
            if let Some(motion) = view
                .motion
                .as_mut()
                .filter(|motion| !motion.is_coordinated_relayout())
                && let Some(resize) = motion.as_resize_mut()
                && resize.paced_by(output_name)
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
                .filter(|motion| !motion.is_coordinated_relayout())
                .and_then(GeometryMotion::as_resize)
                .is_some_and(|resize| resize.paced_by(output_name) && resize.pending.is_some())
        });
        let completed = self
            .views
            .iter_mut()
            .filter_map(|view| {
                let resize = view
                    .motion
                    .as_mut()
                    .filter(|motion| !motion.is_coordinated_relayout())?
                    .as_resize_mut()?;
                (resize.paced_by(output_name) && resize.accept()).then_some(view.id())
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

    pub(crate) fn materialize_window_resize_frame(&mut self, output_name: &str) -> bool {
        let mut changed = false;
        for resize in self
            .views
            .iter_mut()
            .filter_map(|view| view.motion.as_mut().and_then(GeometryMotion::as_resize_mut))
            .filter(|resize| resize.paced_by(output_name))
        {
            changed |= resize.mark_materialized();
        }
        self.resume_queued_resize_transaction() || changed
    }

    pub(in crate::shell) fn resize_destination_is_materialized(&self) -> bool {
        self.views
            .iter()
            .filter_map(|view| view.motion.as_ref().and_then(GeometryMotion::as_resize))
            .all(|resize| resize.materialized)
    }

    pub(crate) fn window_resize_paces_output(&self, output_name: &str) -> bool {
        let relayout_held = self.window_relayout_clock_is_held();
        self.views.iter().any(|view| {
            view.motion
                .as_ref()
                .and_then(GeometryMotion::as_resize)
                .is_some_and(|resize| {
                    resize.draws_on(output_name)
                        && if resize.is_coordinated_relayout() {
                            !relayout_held
                        } else {
                            !resize.core.is_held()
                        }
                })
        })
    }

    pub(in crate::shell) fn hold_window_resizes(&mut self) -> bool {
        let mut changed = self.hold_window_relayout_clock();
        for view in &mut self.views {
            if let Some(resize) = view.motion.as_mut().and_then(GeometryMotion::as_resize_mut) {
                resize.clear_pending();
                if !resize.is_coordinated_relayout() {
                    resize.core.hold();
                }
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn settle_window_resizes(&mut self) -> bool {
        // only resizes settle here; a movement on another view keeps running
        let drawn = self
            .views
            .iter()
            .map(crate::shell::view::View::id)
            .filter_map(|id| Some((id, self.resize_accepted_drawn(id)?)))
            .collect::<Vec<_>>();
        let endpoints = self
            .views
            .iter()
            .filter_map(|view| {
                let motion = view.motion.as_ref()?;
                motion.as_resize()?;
                Some((view.id(), motion.target_presentation()))
            })
            .collect::<Vec<_>>();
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
        for (id, (outer, content)) in endpoints {
            self.record_motion_endpoint(id, outer, content);
        }
        for (id, drawn) in drawn {
            self.record_presented_drawn(id, drawn);
        }
        self.prune_relayout_batch();
        changed
    }

    pub(in crate::shell) fn resize_accepted_target(
        &self,
        id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect, &str, bool)> {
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
            resize.pacing_output(),
            resize.exclusive_output(),
        ))
    }

    /// the geometry a live resize last drew, when that is not its slot
    pub(in crate::shell) fn resize_accepted_drawn(&self, id: ViewId) -> Option<ResizeGeometry> {
        let resize = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .motion
            .as_ref()?
            .as_resize()?;
        resize.accepted_residual()?;
        Some(resize.drawn_at(resize.accepted, resize.accepted_progress))
    }

    /// the residual an interrupted resize still owes, so a round superseding
    /// it continues the transform instead of settling it and popping
    pub(in crate::shell) fn resize_accepted_residual(&self, id: ViewId) -> Option<ResizeResidual> {
        self.views
            .iter()
            .find(|view| view.id() == id)?
            .motion
            .as_ref()?
            .as_resize()?
            .accepted_residual()
    }

    pub(in crate::shell) fn resize_is_transformed(&self, id: ViewId) -> bool {
        self.resize_accepted_residual(id).is_some()
    }

    pub(in crate::shell) fn resize_accepted_visual(&self, id: ViewId) -> Option<ResizeVisual> {
        let resize = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .motion
            .as_ref()?
            .as_resize()?;
        Some(ResizeVisual {
            tab_alpha: interpolate_f32(
                resize.source_visual.tab_alpha,
                resize.target_visual.tab_alpha,
                resize.accepted_progress,
            ),
            fade: interpolate_f32(
                resize.source_visual.fade,
                resize.target_visual.fade,
                resize.accepted_progress,
            ),
            radius: interpolate_radius(
                resize.source_visual.radius,
                resize.target_visual.radius,
                resize.accepted_progress,
            ),
        })
    }

    pub(in crate::shell) fn resize_scene_sample(&self, id: ViewId) -> Option<ResizeSceneSample> {
        let view = self.views.iter().find(|view| view.id() == id)?;
        let mut sample = view
            .motion
            .as_ref()
            .and_then(GeometryMotion::as_resize)
            .map(WindowResize::scene_sample)?;
        // the content opacity is the live window_opacity sample, so a drop
        // regains full strength on that clock rather than on the travel's
        sample.opacity =
            (sample.opacity * self.drawn_opacity(view).content.value()).clamp(0.0, 1.0);
        let move_target = (self.desktop.move_overlay() == Some(id))
            .then(|| self.desktop.target(id))
            .flatten();
        Some(move_target.map_or(sample, |target| sample.translated_to(target)))
    }

    pub(in crate::shell) fn resize_damage(&self, id: ViewId) -> Option<SceneDamage> {
        let view = self.views.iter().find(|view| view.id() == id)?;
        view.motion
            .as_ref()?
            .as_resize()?
            .damage(self.presented_is_special(id))
    }
}

/// every member of a round travels straight, mixed-axis or not
fn interpolate_geometry(
    source: ResizeGeometry,
    target: ResizeGeometry,
    progress: f64,
) -> Result<ResizeGeometry, crate::animation::GeometryError> {
    let travel = |from: LayoutRect, to: LayoutRect| interpolate_rect(from, to, progress);
    let outer = travel(source.outer, target.outer)?;
    // the content follows its outer rectangle by interpolated insets
    let fallback = travel(source.content, target.content)?;
    Ok(ContentInsets::of(source)
        .zip(ContentInsets::of(target))
        .map_or(
            ResizeGeometry {
                outer,
                content: fallback,
            },
            |(from, to)| {
                ResizeGeometry::from_insets(outer, from.interpolated(to, progress), fallback)
            },
        ))
}

impl crate::shell::hit_test::SceneResize {
    /// true when the renderer must hold an image of where this window came from
    pub(crate) fn samples_source_frame(&self) -> bool {
        self.content_path().samples_source_frame()
    }

    /// how far this resize's crop may legitimately leave the frame it submits
    pub(crate) fn edge_extension(&self) -> i32 {
        self.content_path().edge_extension()
    }

    fn content_path(&self) -> ResizeContentPath {
        resize_content_path(
            ResizeGeometry {
                outer: self.source_outer,
                content: self.source_content,
            },
            ResizeGeometry {
                outer: self.target_outer,
                content: self.target_content,
            },
        )
    }
}

pub(in crate::shell) fn resize_content_path(
    source: ResizeGeometry,
    target: ResizeGeometry,
) -> ResizeContentPath {
    if contains_size(source.content.size, target.content.size) {
        ResizeContentPath::Covering(FrozenResizeContent::Source)
    } else if contains_size(target.content.size, source.content.size) {
        ResizeContentPath::Covering(FrozenResizeContent::Destination)
    } else {
        ResizeContentPath::Mixed(MixedChangeover::of(
            source.content.size,
            target.content.size,
        ))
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
    let horizontal = interpolate_rect_axis(
        source.location.0,
        source.size.0,
        target.location.0,
        target.size.0,
        progress,
    )?;
    let vertical = interpolate_rect_axis(
        source.location.1,
        source.size.1,
        target.location.1,
        target.size.1,
        progress,
    )?;
    Ok(LayoutRect::new(
        (horizontal.0, vertical.0),
        (horizontal.1, vertical.1),
    ))
}

/// interpolates an axis by its near and far edges, then derives its extent
fn interpolate_rect_axis(
    source_location: i32,
    source_size: i32,
    target_location: i32,
    target_size: i32,
    progress: f64,
) -> Result<(i32, i32), crate::animation::GeometryError> {
    if source_size < 0 || target_size < 0 {
        return Err(crate::animation::GeometryError::NegativeSize);
    }
    let location = interpolate_i32(source_location, target_location, progress)?;
    let source_far = source_location.saturating_add(source_size);
    let target_far = target_location.saturating_add(target_size);
    let far = interpolate_i32(source_far, target_far, progress)?;
    Ok((location, far.saturating_sub(location).max(0)))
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

fn union_rectangles(
    first: Rectangle<i32, Logical>,
    second: Rectangle<i32, Logical>,
) -> Rectangle<i32, Logical> {
    let left = first.loc.x.min(second.loc.x);
    let top = first.loc.y.min(second.loc.y);
    let right = first
        .loc
        .x
        .saturating_add(first.size.w)
        .max(second.loc.x.saturating_add(second.size.w));
    let bottom = first
        .loc
        .y
        .saturating_add(first.size.h)
        .max(second.loc.y.saturating_add(second.size.h));
    Rectangle::new(
        (left, top).into(),
        (right.saturating_sub(left), bottom.saturating_sub(top)).into(),
    )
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
        ContentInsets, FrozenResizeContent, MixedChangeover, ResizeContentPath, ResizeEnd,
        ResizeGeometry, ResizeResidual, ResizeVisual, WindowResize, interpolate_geometry,
        interpolate_radius, interpolate_rect, resize_content_path,
    };
    use crate::{
        animation::TransitionGeneration, layout::LayoutRect, shell::appearance::PresentedAppearance,
    };

    fn spec() -> sweets_config::AnimationSpec {
        let source = b"sweets.animations({ enabled = true, window_move = { duration = 100, curve = { 0, 0, 1, 1 } } })";
        sweets_config::load_source(std::path::Path::new("/test/resize.lua"), source)
            .expect("valid animation config")
            .animations()
            .window_move()
    }

    fn mixed(source: (i32, i32), target: (i32, i32)) -> ResizeContentPath {
        ResizeContentPath::Mixed(MixedChangeover::of(source, target))
    }

    #[test]
    fn resize_keeps_curve_bounds_for_owned_and_coordinated_samples() {
        use super::super::motion::MotionClock;

        for coordinated in [false, true] {
            for (curve, overshoots) in [
                ("0.34, 1.56, 0.64, 1", true),
                ("0.36, 0, 0.66, -0.56", false),
            ] {
                let config = format!(
                    "sweets.animations({{ enabled = true, window_move = {{ duration = 100, curve = {{ {curve} }} }} }})"
                );
                let spec = sweets_config::load_source(
                    std::path::Path::new("/test/resize.lua"),
                    config.as_bytes(),
                )
                .expect("valid curve")
                .animations()
                .window_move();
                let source = geometry((100, 80), (408, 208), (400, 200));
                let target = geometry((20, 120), (208, 408), (200, 400));
                let visual = ResizeVisual {
                    fade: 1.0,
                    tab_alpha: 1.0,
                    radius: sweets_config::CornerRadius::uniform(24),
                };
                let end = |geometry| ResizeEnd { geometry, visual };
                let generation = TransitionGeneration::FIRST;
                let mut resize = if coordinated {
                    WindowResize::participant(
                        generation,
                        "test".to_owned(),
                        end(source),
                        end(target),
                        None,
                    )
                } else {
                    WindowResize::new(
                        generation,
                        "test".to_owned(),
                        end(source),
                        end(target),
                        None,
                        spec,
                    )
                };
                let mut clock = MotionClock::new(generation, spec);
                for at in [0, 50, 100] {
                    let sample = clock
                        .begin_sample(Duration::from_millis(at))
                        .expect("fresh sample");
                    if coordinated {
                        assert!(resize.prepare_shared(sample));
                    } else {
                        assert!(resize.prepare(Duration::from_millis(at)));
                    }
                    if at == 50 {
                        assert_eq!(
                            resize.pending.expect("prepared resize").progress,
                            if overshoots { 1.0 } else { 0.0 }
                        );
                        assert_eq!(
                            resize.scene_sample().geometry,
                            if overshoots { target } else { source }
                        );
                    }
                    let accepted = clock.accept(sample);
                    let done = if coordinated {
                        resize.accept_shared(accepted)
                    } else {
                        resize.accept()
                    };
                    assert_eq!(done, at == 100);
                }
                assert_eq!(resize.accepted, target);
            }
        }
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
            fade: 0.8,
            tab_alpha: 1.0,
            radius: sweets_config::CornerRadius::from_corners([20, 16, 12, 8]),
        }
        .during_opening(0.5, 0.5);

        assert!((visual.fade - 0.4).abs() < f32::EPSILON);
        assert_eq!(visual.radius.corners(), [10, 8, 6, 4]);
        let enlarged = visual.during_opening(1.0, 1.2);
        assert_eq!(enlarged.radius.corners(), [12, 10, 7, 5]);
    }

    #[test]
    fn a_derived_geometry_keeps_every_inset() {
        let source = geometry((10, 20), (208, 158), (200, 150));
        let target = geometry((41, 51), (409, 309), (401, 301));
        let insets = |geometry: ResizeGeometry| {
            ContentInsets::of(geometry).expect("a content rectangle inside its outer one")
        };
        let expected = insets(source);
        assert_eq!(expected, insets(target), "the fixture ends share a border");

        for step in 0..=20 {
            let progress = f64::from(step) / 20.0;
            let sample = interpolate_geometry(source, target, progress)
                .expect("interpolation stays in range");
            assert_eq!(insets(sample), expected, "interpolated at {progress}");
            let scale = 0.2 + 0.8 * progress;
            let residual = ResizeResidual::new(scale, (0, 0)).applied(source);
            let scaled = insets(residual);
            assert_eq!(scaled.left, scaled.right, "residual at {scale}");
            assert_eq!(scaled.top, scaled.bottom, "residual at {scale}");
            assert_eq!(scaled.left, scaled.top, "residual at {scale}");
        }
    }

    #[test]
    fn rectangle_interpolation_keeps_a_shared_far_edge_fixed() {
        let source = LayoutRect::new((100, 100), (101, 101));
        let target = LayoutRect::new((0, 0), (201, 201));

        let sample = interpolate_rect(source, target, 0.005).expect("valid interpolation");

        assert_eq!(
            (
                sample.location.0.saturating_add(sample.size.0),
                sample.location.1.saturating_add(sample.size.1),
            ),
            (201, 201),
        );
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
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
        );
        let mut resize = WindowResize::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            ResizeEnd {
                geometry: source,
                visual: appearance.into(),
            },
            ResizeEnd {
                geometry: target,
                visual: appearance.into(),
            },
            None,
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
    fn interrupted_resize_uses_the_last_accepted_geometry_as_its_first_frame() {
        let source = geometry((1_928, 8), (1_264, 884), (1_256, 876));
        let first_target = geometry((8, 8), (2_544, 1_424), (2_536, 1_416));
        let appearance = PresentedAppearance::new(
            Default::default(),
            sweets_config::BlurConfig::default(),
            0,
            sweets_config::CornerRadius::uniform(24),
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
        );
        let end = |geometry| ResizeEnd {
            geometry,
            visual: appearance.into(),
        };
        let mut first = WindowResize::new(
            TransitionGeneration::FIRST,
            "DP-2".to_owned(),
            end(source),
            end(first_target),
            None,
            spec(),
        );
        first.prepare(Duration::ZERO);
        first.accept();
        first.prepare(Duration::from_millis(40));
        first.accept();
        let accepted = first.accepted;

        let mut reversed = WindowResize::new(
            TransitionGeneration::FIRST.next(),
            "DP-1".to_owned(),
            end(accepted),
            end(source),
            None,
            spec(),
        );
        reversed.prepare(Duration::from_millis(41));

        assert_eq!(reversed.scene_sample().geometry, accepted);
    }

    #[test]
    fn an_inherited_opening_transform_starts_at_the_pose_and_ends_exact() {
        let source = geometry((10, 20), (208, 158), (200, 150));
        let target = geometry((40, 50), (408, 308), (400, 300));
        let appearance = PresentedAppearance::new(
            Default::default(),
            sweets_config::BlurConfig::default(),
            0,
            sweets_config::CornerRadius::uniform(24),
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
        );
        let residual = ResizeResidual::new(0.5, (0, 0));
        let mut resize = WindowResize::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            ResizeEnd {
                geometry: source,
                visual: appearance.into(),
            },
            ResizeEnd {
                geometry: target,
                visual: appearance.into(),
            },
            Some(residual),
            spec(),
        );

        // the first frame has to reproduce what the opening left on screen,
        // which is the source slot seen through the inherited transform
        resize.prepare(Duration::ZERO);
        let first = resize.scene_sample();
        assert_eq!(first.geometry, source);
        assert_eq!(first.drawn, residual.applied(source));
        assert!(!resize.accept());

        // half way the slot is between its ends and so is the transform, so
        // the drawn rectangle is neither the slot nor a plain interpolation
        resize.prepare(Duration::from_millis(50));
        let midpoint = resize.scene_sample();
        assert_ne!(midpoint.drawn, midpoint.geometry);
        assert_eq!(midpoint.drawn, residual.at(0.5).applied(midpoint.geometry));
        assert!(!resize.accept());

        // the transform reaches identity exactly when the slot does, so the
        // endpoint is the target and nothing settles it into place
        resize.prepare(Duration::from_millis(100));
        let endpoint = resize.scene_sample();
        assert_eq!(endpoint.geometry, target);
        assert_eq!(endpoint.drawn, target);
        assert!(resize.accept());
        assert!(resize.accepted_residual().is_none());
    }

    #[test]
    fn a_resize_without_an_inherited_transform_draws_its_slot() {
        let source = geometry((10, 20), (208, 158), (200, 150));
        let target = geometry((40, 50), (408, 308), (400, 300));
        let appearance = PresentedAppearance::new(
            Default::default(),
            sweets_config::BlurConfig::default(),
            0,
            sweets_config::CornerRadius::uniform(24),
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
        );
        let mut resize = WindowResize::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            ResizeEnd {
                geometry: source,
                visual: appearance.into(),
            },
            ResizeEnd {
                geometry: target,
                visual: appearance.into(),
            },
            None,
            spec(),
        );

        resize.prepare(Duration::from_millis(50));
        let sample = resize.scene_sample();
        assert_eq!(sample.drawn, sample.geometry);
        assert!(resize.accepted_residual().is_none());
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
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
        );
        let mut resize = WindowResize::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            ResizeEnd {
                geometry: source,
                visual: appearance.into(),
            },
            ResizeEnd {
                geometry: target,
                visual: appearance.into(),
            },
            None,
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
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
        );
        let mut resize = WindowResize::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            ResizeEnd {
                geometry: source,
                visual: appearance.into(),
            },
            ResizeEnd {
                geometry: target,
                visual: appearance.into(),
            },
            None,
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
        let middle = interpolate_geometry(source, target, 0.5).expect("valid interpolation");
        assert_eq!(middle.outer, LayoutRect::new((60, 100), (308, 308)));
        assert_eq!(middle.content, LayoutRect::new((64, 104), (300, 300)));
        assert!(path.edge_extension() > 0, "a mixed path is extended");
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
    fn covering_endpoint_is_selected_and_a_mixed_axis_changes_over_once() {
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

        let opposed = geometry((40, 70), (408, 108), (400, 100));
        let path = resize_content_path(source, opposed);
        assert_eq!(path, mixed((200, 150), (400, 100)));
        assert_eq!(path.frame_at(0.0), FrozenResizeContent::Source);
        assert_eq!(path.frame_at(0.19), FrozenResizeContent::Source);
        assert_eq!(path.frame_at(0.2), FrozenResizeContent::Destination);
        assert_eq!(path.frame_at(1.0), FrozenResizeContent::Destination);
    }

    #[test]
    fn a_mixed_axis_crop_leaves_its_frame_by_no_more_than_the_bound() {
        let source = geometry((10, 20), (208, 158), (200, 150));
        let target = geometry((40, 70), (408, 108), (400, 100));
        let path = resize_content_path(source, target);
        let bound = path.edge_extension();

        let (shrink, grow) = (150.0_f64 - 100.0, 400.0_f64 - 200.0);
        assert_eq!(bound, (shrink * grow / (shrink + grow)).ceil() as i32);

        let mut worst = 0;
        for step in 0..=200 {
            let progress = f64::from(step) / 200.0;
            let sample = interpolate_geometry(source, target, progress)
                .expect("mixed-axis interpolation stays in range");
            let frame = match path.frame_at(progress) {
                FrozenResizeContent::Source => source,
                FrozenResizeContent::Destination => target,
            };
            worst = worst
                .max(sample.content.size.0 - frame.content.size.0)
                .max(sample.content.size.1 - frame.content.size.1);
        }
        assert!(worst <= bound, "{worst} exceeds the bound {bound}");
        // and the bound is reached, so it is the real cost rather than slack
        assert!(worst > bound - 2, "{worst} is far under the bound {bound}");
    }

    #[test]
    fn a_lopsided_mixed_axis_path_is_extended_by_only_its_small_axis() {
        let source = geometry((1_030, 8), (1_518, 366), (1_510, 358));
        let target = geometry((1_284, 8), (1_264, 370), (1_256, 362));
        let path = resize_content_path(source, target);
        assert_eq!(path, mixed((1_510, 358), (1_256, 362)));
        assert!(path.edge_extension() <= 4, "{}", path.edge_extension());

        for step in 0..=200 {
            let progress = f64::from(step) / 200.0;
            let sample = interpolate_geometry(source, target, progress)
                .expect("mixed-axis interpolation stays in range")
                .outer;
            assert_eq!(
                sample.location.0 + sample.size.0,
                source.outer.location.0 + source.outer.size.0,
                "the shared edge moved at {progress}"
            );
        }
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
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
        );
        let visual = appearance.into();
        let generation = TransitionGeneration::FIRST;
        let mut first = WindowResize::new(
            generation,
            "test".to_owned(),
            ResizeEnd {
                geometry: first_source,
                visual,
            },
            ResizeEnd {
                geometry: first_target,
                visual,
            },
            None,
            spec(),
        );
        let mut second = WindowResize::new(
            generation,
            "test".to_owned(),
            ResizeEnd {
                geometry: second_source,
                visual,
            },
            ResizeEnd {
                geometry: second_target,
                visual,
            },
            None,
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
            ResizeEnd {
                geometry: first_accepted,
                visual,
            },
            ResizeEnd {
                geometry: first_source,
                visual,
            },
            None,
            spec(),
        );
        let mut second_reverse = WindowResize::new(
            next_generation,
            "test".to_owned(),
            ResizeEnd {
                geometry: second_accepted,
                visual,
            },
            ResizeEnd {
                geometry: second_source,
                visual,
            },
            None,
            spec(),
        );
        assert!(first_reverse.prepare(Duration::from_millis(41)));
        assert!(second_reverse.prepare(Duration::from_millis(41)));
        assert_eq!(first_reverse.scene_sample().geometry, first_accepted);
        assert_eq!(second_reverse.scene_sample().geometry, second_accepted);
    }
}
