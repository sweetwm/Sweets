use std::time::Duration;

use smithay::backend::renderer::{element::Id, utils::CommitCounter};
use smithay::wayland::compositor::Barrier;

use crate::{
    animation::{AnimationFrameSample, Timeline, TimingFunction, TransitionGeneration},
    desktop::ViewId,
    layout::LayoutRect,
};

use super::{SceneBlur, ShellState, effect::RetainedProtocolBlurs, hit_test::SceneDamage};

#[derive(Clone, Copy, Debug)]
struct PendingOpenSample {
    frame: AnimationFrameSample,
    fade: f32,
    scale: f64,
    offset: (i32, i32),
    endpoint: bool,
}

#[derive(Clone, Copy, Debug)]
enum OpenPhase {
    Source,
    Running(Timeline),
    RapidHandoff(Timeline),
}

const RAPID_MAP_HANDOFF_MAX: Duration = Duration::from_millis(48);

pub(super) struct WindowOpenFade {
    generation: TransitionGeneration,
    output_name: String,
    outer: LayoutRect,
    content: LayoutRect,
    accepted_fade: f32,
    accepted_scale: f64,
    accepted_offset: (i32, i32),
    pending: Option<PendingOpenSample>,
    materialized: bool,
    rapid_handoff_requested: bool,
    accepted_at: Duration,
    phase: OpenPhase,
    spec: OpenFadeSpec,
    protocol_blurs: RetainedProtocolBlurs,
    damage_id: Id,
    damage_commit: CommitCounter,
}

#[derive(Clone, Copy, Debug)]
struct OpenFadeSpec {
    visual: sweets_config::WindowAnimationSpec,
    restore: bool,
}

impl OpenFadeSpec {
    fn opening(spec: sweets_config::WindowOpenAnimationSpec) -> Self {
        Self {
            visual: spec,
            restore: false,
        }
    }

    fn restore(spec: sweets_config::WindowAnimationSpec) -> Self {
        Self {
            visual: spec,
            restore: true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct OpenFadeSceneSample {
    pub(super) generation: TransitionGeneration,
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
    pub(super) geometry_outer: LayoutRect,
    pub(super) geometry_content: LayoutRect,
    pub(super) fade: f32,
    pub(super) scale: f64,
    pub(super) offset: (i32, i32),
    pub(super) effect: sweets_config::WindowAnimationType,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct OpenAcceptedPresentation {
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
    pub(super) fade: f32,
    pub(super) scale: f64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct OpenCloseHandoff {
    pub(super) interrupted_opening: bool,
    pub(super) alpha: f32,
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
    pub(super) anchor: LayoutRect,
    pub(super) scale: f64,
    pub(super) offset: (i32, i32),
}

impl WindowOpenFade {
    pub(super) fn is_restore(&self) -> bool {
        self.spec.restore
    }

    pub(super) fn generation(&self) -> TransitionGeneration {
        self.generation
    }

    pub(super) fn output_name(&self) -> &str {
        &self.output_name
    }

    fn new(
        generation: TransitionGeneration,
        output_name: String,
        outer: LayoutRect,
        content: LayoutRect,
        spec: sweets_config::WindowOpenAnimationSpec,
    ) -> Self {
        Self::from_spec(
            generation,
            output_name,
            outer,
            content,
            OpenFadeSpec::opening(spec),
        )
    }

    fn new_restore(
        generation: TransitionGeneration,
        output_name: String,
        outer: LayoutRect,
        content: LayoutRect,
        spec: sweets_config::WindowAnimationSpec,
    ) -> Self {
        Self::from_spec(
            generation,
            output_name,
            outer,
            content,
            OpenFadeSpec::restore(spec),
        )
    }

    fn from_spec(
        generation: TransitionGeneration,
        output_name: String,
        outer: LayoutRect,
        content: LayoutRect,
        spec: OpenFadeSpec,
    ) -> Self {
        Self {
            generation,
            output_name,
            outer,
            content,
            accepted_fade: 0.0,
            accepted_scale: opening_scale(spec, 0.0),
            accepted_offset: opening_offset(spec, 0.0),
            pending: None,
            materialized: false,
            rapid_handoff_requested: false,
            accepted_at: Duration::ZERO,
            phase: OpenPhase::Source,
            spec,
            protocol_blurs: RetainedProtocolBlurs::default(),
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
        }
    }

    pub(super) fn retained_protocol_blurs(&self, candidate: Vec<SceneBlur>) -> Vec<SceneBlur> {
        self.protocol_blurs.resolve(candidate)
    }

    fn prepare(&mut self, sampled_at: Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (progress, endpoint) = match self.phase {
            OpenPhase::Source => (0.0, false),
            OpenPhase::Running(timeline) | OpenPhase::RapidHandoff(timeline) => (
                timeline.bounded_value(sampled_at).unwrap_or(1.0),
                timeline.is_done(sampled_at),
            ),
        };
        let fade = progress as f32;
        self.damage_commit.increment();
        self.pending = Some(PendingOpenSample {
            frame: AnimationFrameSample::new(self.generation, sampled_at),
            fade: fade.clamp(0.0, 1.0),
            scale: opening_scale(self.spec, progress),
            offset: opening_offset(self.spec, progress),
            endpoint,
        });
        true
    }

    fn accept(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        if pending.frame.generation() != self.generation {
            return false;
        }
        // The renderer accepts its immutable opening texture before this
        // frame sample is committed. A later relayout may only take ownership
        // after that texture exists, otherwise a rapid second map has no
        // source image and forces the complete resize batch to fall back.
        self.materialized = true;
        self.accepted_fade = pending.fade;
        self.accepted_scale = pending.scale;
        self.accepted_offset = pending.offset;
        self.accepted_at = pending.frame.sampled_at();
        match self.phase {
            OpenPhase::Source => {
                let timeline = if self.rapid_handoff_requested {
                    rapid_handoff_timeline(0.0, pending.frame.sampled_at())
                } else {
                    Timeline::from_config(
                        true,
                        0.0,
                        1.0,
                        pending.frame.sampled_at(),
                        self.spec.visual.animation(),
                    )
                    .ok()
                    .flatten()
                };
                if let Some(timeline) = timeline {
                    self.phase = if self.rapid_handoff_requested {
                        OpenPhase::RapidHandoff(timeline)
                    } else {
                        OpenPhase::Running(timeline)
                    };
                    false
                } else {
                    self.accepted_fade = 1.0;
                    self.accepted_scale = 1.0;
                    self.accepted_offset = (0, 0);
                    true
                }
            }
            OpenPhase::Running(_) if pending.endpoint => {
                self.accepted_fade = 1.0;
                self.accepted_scale = 1.0;
                self.accepted_offset = (0, 0);
                true
            }
            OpenPhase::Running(_) if self.rapid_handoff_requested => {
                self.phase = OpenPhase::RapidHandoff(
                    rapid_handoff_timeline(
                        f64::from(self.accepted_fade),
                        pending.frame.sampled_at(),
                    )
                    .expect("rapid opening handoff has a non-zero bounded duration"),
                );
                false
            }
            OpenPhase::Running(_) => false,
            OpenPhase::RapidHandoff(_) if pending.endpoint => {
                self.accepted_fade = 1.0;
                self.accepted_scale = 1.0;
                self.accepted_offset = (0, 0);
                true
            }
            OpenPhase::RapidHandoff(_) => false,
        }
    }

    fn request_rapid_handoff(&mut self) {
        if self.rapid_handoff_requested {
            return;
        }
        self.rapid_handoff_requested = true;
        if self.pending.is_none() && self.materialized {
            self.phase = OpenPhase::RapidHandoff(
                rapid_handoff_timeline(f64::from(self.accepted_fade), self.accepted_at)
                    .expect("rapid opening handoff has a non-zero bounded duration"),
            );
        }
    }

    fn scene_sample(&self) -> OpenFadeSceneSample {
        let (fade, scale, offset) = self.pending.map_or(
            (
                self.accepted_fade,
                self.accepted_scale,
                self.accepted_offset,
            ),
            |sample| (sample.fade, sample.scale, sample.offset),
        );
        let geometry_outer =
            transform_layout_rect(self.outer, self.outer, scale, offset).unwrap_or(self.outer);
        let geometry_content =
            transform_layout_rect(self.content, self.outer, scale, offset).unwrap_or(self.content);
        OpenFadeSceneSample {
            generation: self.generation,
            outer: self.outer,
            content: self.content,
            geometry_outer,
            geometry_content,
            fade,
            scale,
            offset,
            effect: self.spec.visual.effect(),
        }
    }

    fn accepted_presentation(&self) -> OpenAcceptedPresentation {
        OpenAcceptedPresentation {
            outer: transform_layout_rect(
                self.outer,
                self.outer,
                self.accepted_scale,
                self.accepted_offset,
            )
            .unwrap_or(self.outer),
            content: transform_layout_rect(
                self.content,
                self.outer,
                self.accepted_scale,
                self.accepted_offset,
            )
            .unwrap_or(self.content),
            fade: self.accepted_fade,
            scale: self.accepted_scale,
        }
    }

    fn is_materialized(&self) -> bool {
        self.materialized
    }

    fn accepted_handoff(&self) -> OpenCloseHandoff {
        let outer = transform_layout_rect(
            self.outer,
            self.outer,
            self.accepted_scale,
            self.accepted_offset,
        )
        .unwrap_or(self.outer);
        OpenCloseHandoff {
            interrupted_opening: true,
            alpha: self.accepted_fade,
            outer,
            content: self.content,
            anchor: self.outer,
            scale: self.accepted_scale,
            offset: self.accepted_offset,
        }
    }

    fn damage(&self, special: bool) -> Option<SceneDamage> {
        self.pending?;
        Some(SceneDamage {
            id: self.damage_id.clone(),
            commit: self.damage_commit,
            geometry: transition_damage_bounds(
                self.outer,
                opening_endpoint_offset(self.spec),
                crate::rendering::MAX_EXPANDED_RADIUS,
            ),
            output_name: self.output_name.clone(),
            exclusive_output: true,
            special,
        })
    }
}

impl ShellState {
    pub(super) fn mark_initial_open_fade(&mut self, id: ViewId) {
        let spec = self.animations.window_open();
        let eligible = self.animations.enabled()
            && spec.enabled()
            && !spec.duration().is_zero()
            && self.desktop.is_visible(id);
        if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
            view.pending_open_fade = eligible;
            view.pending_restore_fade = false;
            view.pending_restore_barrier = None;
        }
    }

    /// Begins every newly-visible first map at the held-presentation handoff.
    /// The return value admits a topology relayout only when the membership
    /// change consists exclusively of these opening views
    pub(super) fn begin_ready_open_fades(
        &mut self,
        source_order: &[ViewId],
        target_order: &[ViewId],
        covering_ready: bool,
        barrier: &Barrier,
    ) -> bool {
        let added = target_order
            .iter()
            .copied()
            .filter(|id| !source_order.contains(id))
            .collect::<Vec<_>>();
        let reversed = self.handoff_ready_minimize_transaction(barrier, &added, covering_ready);
        let pending = self
            .views
            .iter()
            .filter(|view| {
                view.pending_open_fade
                    || (view.pending_restore_fade
                        && view.pending_restore_barrier.as_ref() == Some(barrier))
            })
            .map(|view| view.id())
            .collect::<Vec<_>>();
        let coordinated =
            coordinated_open_membership(source_order, target_order, &pending, covering_ready);

        let open_spec = self.animations.window_open();
        let restore_spec = self.animations.window_minimize();
        let restore_ids = self
            .views
            .iter()
            .filter(|view| {
                view.pending_restore_fade && view.pending_restore_barrier.as_ref() == Some(barrier)
            })
            .map(|view| view.id())
            .collect::<Vec<_>>();
        let enabled = coordinated && self.animations.enabled();
        for view in &mut self.views {
            view.pending_open_fade = false;
            if view.pending_restore_barrier.as_ref() == Some(barrier) {
                view.pending_restore_fade = false;
                view.pending_restore_barrier = None;
            }
        }
        if !enabled {
            return false;
        }

        let mut started = reversed.len();
        for id in &added {
            if reversed.contains(id) {
                continue;
            }
            let restoring = restore_ids.contains(id);
            let family_enabled = if restoring {
                restore_spec.enabled() && !restore_spec.duration().is_zero()
            } else {
                open_spec.enabled() && !open_spec.duration().is_zero()
            };
            if !family_enabled {
                continue;
            }
            let Some((outer, content, output_name)) = self.views.iter().find_map(|view| {
                (view.id() == *id).then(|| {
                    Some((
                        view.presented_target()?.0,
                        view.presented_target()?.1,
                        view.presented_output_name()?.to_owned(),
                    ))
                })?
            }) else {
                continue;
            };
            if !positive(outer)
                || !positive(content)
                || !self.desktop.is_visible(*id)
                || self.desktop.output_name_for_view(*id) != Some(output_name.as_str())
            {
                continue;
            }
            let generation = self.next_open_generation;
            self.next_open_generation = self.next_open_generation.next();
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == *id) {
                view.open_fade = Some(if restoring {
                    WindowOpenFade::new_restore(
                        generation,
                        output_name,
                        outer,
                        content,
                        restore_spec,
                    )
                } else {
                    WindowOpenFade::new(generation, output_name, outer, content, open_spec)
                });
                started += 1;
            }
        }
        started == added.len()
    }

    pub(crate) fn prepare_window_open_frame(
        &mut self,
        output_name: &str,
        sampled_at: Duration,
    ) -> bool {
        let invalid = self
            .views
            .iter()
            .filter_map(|view| {
                let open = view.open_fade.as_ref()?;
                if open.output_name != output_name {
                    return None;
                }
                let visible = self.desktop.is_visible(view.id());
                let desktop_output = self.desktop.output_name_for_view(view.id());
                let presented = self.presented_target(view.id());
                let expected = Some((open.outer, open.content));
                // A deferred rapid map deliberately changes logical geometry
                // while the old opening endpoint remains the visible source.
                // Its held membership and stored geometry stay authoritative
                // until the endpoint handoff; only a real visibility/output
                // ownership loss may retire it in that interval.
                let geometry_lost = opening_geometry_lost(
                    presented,
                    expected,
                    self.deferred_map_capture_is_pending(),
                );
                let invalid = !visible || desktop_output != Some(output_name) || geometry_lost;
                invalid.then_some(view.id())
            })
            .collect::<Vec<_>>();
        for id in invalid {
            let desktop_output = self.desktop.output_name_for_view(id);
            let presented = self.presented_target(id);
            let expected = self
                .views
                .iter()
                .find(|view| view.id() == id)
                .and_then(|view| view.open_fade.as_ref())
                .map(|open| (open.outer, open.content));
            tracing::debug!(
                ?id,
                output_name,
                ?desktop_output,
                ?presented,
                ?expected,
                "retiring an opening presentation whose ownership geometry changed"
            );
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.open_fade = None;
            }
        }
        let mut prepared = false;
        for view in &mut self.views {
            if let Some(open) = &mut view.open_fade
                && open.output_name == output_name
            {
                prepared |= open.prepare(sampled_at);
            }
        }
        prepared
    }

    pub(crate) fn accept_window_open_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.views.iter().any(|view| {
            view.open_fade
                .as_ref()
                .is_some_and(|open| open.output_name == output_name && open.pending.is_some())
        });
        let completed = self
            .views
            .iter_mut()
            .filter_map(|view| {
                let id = view.id();
                let open = view.open_fade.as_mut()?;
                if open.output_name != output_name || !open.accept() {
                    return None;
                }
                Some((id, open.outer, open.content, open.output_name.clone()))
            })
            .collect::<Vec<_>>();
        for (id, outer, content, open_output) in completed {
            let appearance = self
                .deferred_map_capture_is_pending()
                .then(|| self.current_presented_appearance(id, outer))
                .flatten();
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                if let Some(appearance) = appearance {
                    view.set_presented_target(outer, content, open_output, false, appearance);
                }
                view.open_fade = None;
            }
        }
        let resumed = self.resume_queued_resize_transaction();
        accepted || resumed
    }

    /// Returns true once every live opening owner has submitted at least one
    /// renderer-owned frame. That accepted image is the only valid source for
    /// an opening-to-resize interruption.
    pub(super) fn opening_presentations_are_materialized(&self) -> bool {
        self.views
            .iter()
            .filter_map(|view| view.open_fade.as_ref())
            .all(WindowOpenFade::is_materialized)
    }

    pub(super) fn opening_presentation_is_active(&self) -> bool {
        self.views.iter().any(|view| view.open_fade.is_some())
    }

    pub(super) fn request_rapid_map_open_handoff(&mut self) {
        for open in self
            .views
            .iter_mut()
            .filter_map(|view| view.open_fade.as_mut())
        {
            open.request_rapid_handoff();
        }
    }

    pub(crate) fn window_open_paces_output(&self, output_name: &str) -> bool {
        self.views.iter().any(|view| {
            view.open_fade
                .as_ref()
                .is_some_and(|open| open.output_name == output_name)
        })
    }

    pub(crate) fn settle_window_open_fades(&mut self) -> bool {
        let changed = self.views.iter().any(|view| {
            view.pending_open_fade || view.pending_restore_fade || view.open_fade.is_some()
        });
        for view in &mut self.views {
            view.pending_open_fade = false;
            view.pending_restore_fade = false;
            view.pending_restore_barrier = None;
            view.open_fade = None;
        }
        changed
    }

    pub(super) fn settle_window_restore_fades(&mut self) -> bool {
        let mut changed = false;
        for view in &mut self.views {
            if view.pending_restore_fade {
                view.pending_restore_fade = false;
                view.pending_restore_barrier = None;
                changed = true;
            }
            if view
                .open_fade
                .as_ref()
                .is_some_and(|open| open.spec.restore)
            {
                view.open_fade = None;
                changed = true;
            }
        }
        changed
    }

    pub(super) fn open_fade_scene_sample(&self, id: ViewId) -> Option<OpenFadeSceneSample> {
        self.views
            .iter()
            .find(|view| view.id() == id)?
            .open_fade
            .as_ref()
            .map(WindowOpenFade::scene_sample)
    }

    pub(super) fn open_accepted_presentation(
        &self,
        id: ViewId,
    ) -> Option<OpenAcceptedPresentation> {
        self.views
            .iter()
            .find(|view| view.id() == id)?
            .open_fade
            .as_ref()
            .filter(|open| open.spec.visual.effect() != sweets_config::WindowAnimationType::Fade)
            .map(WindowOpenFade::accepted_presentation)
    }

    pub(super) fn open_fade_damage(&self, id: ViewId) -> Option<SceneDamage> {
        let view = self.views.iter().find(|view| view.id() == id)?;
        view.open_fade
            .as_ref()?
            .damage(self.presented_is_special(id))
    }

    pub(super) fn take_open_fade_for_close(&mut self, id: ViewId) -> OpenCloseHandoff {
        let fallback = OpenCloseHandoff {
            interrupted_opening: false,
            alpha: 1.0,
            outer: self
                .desktop
                .target(id)
                .unwrap_or_else(|| LayoutRect::new((0, 0), (0, 0))),
            content: self
                .desktop
                .content_target(id)
                .unwrap_or_else(|| LayoutRect::new((0, 0), (0, 0))),
            anchor: self
                .desktop
                .target(id)
                .unwrap_or_else(|| LayoutRect::new((0, 0), (0, 0))),
            scale: 1.0,
            offset: (0, 0),
        };
        let Some(view) = self.views.iter_mut().find(|view| view.id() == id) else {
            return fallback;
        };
        view.pending_open_fade = false;
        view.pending_restore_fade = false;
        view.pending_restore_barrier = None;
        view.open_fade
            .take()
            .map_or(fallback, |open| open.accepted_handoff())
    }

    pub(crate) fn settle_window_open_transforms(&mut self) -> bool {
        let mut changed = false;
        for view in &mut self.views {
            if view.open_fade.as_ref().is_some_and(|open| {
                open.spec.visual.effect() != sweets_config::WindowAnimationType::Fade
            }) {
                view.open_fade = None;
                changed = true;
            }
        }
        changed
    }
}

fn opening_geometry_lost(
    presented: Option<(LayoutRect, LayoutRect)>,
    expected: Option<(LayoutRect, LayoutRect)>,
    deferred_map_capture: bool,
) -> bool {
    presented != expected && !deferred_map_capture
}

fn rapid_handoff_timeline(source: f64, start: Duration) -> Option<Timeline> {
    let remaining = (1.0 - source.clamp(0.0, 1.0)).max(f64::EPSILON);
    let duration = RAPID_MAP_HANDOFF_MAX
        .mul_f64(remaining)
        .max(Duration::from_millis(1));
    Timeline::new(source, 1.0, start, duration, TimingFunction::Linear)
        .ok()
        .flatten()
}

fn opening_scale(spec: OpenFadeSpec, progress: f64) -> f64 {
    whole_object_scale(spec.visual, progress)
}

fn opening_offset(spec: OpenFadeSpec, progress: f64) -> (i32, i32) {
    whole_object_offset(spec.visual, progress)
}

fn opening_endpoint_offset(spec: OpenFadeSpec) -> (i32, i32) {
    whole_object_endpoint_offset(spec.visual)
}

pub(super) fn whole_object_scale(spec: sweets_config::WindowAnimationSpec, visibility: f64) -> f64 {
    if spec.effect() != sweets_config::WindowAnimationType::Zoom {
        return 1.0;
    }
    let visibility = visibility.clamp(0.0, 1.0);
    let hidden = spec.scale().value();
    (hidden + (1.0 - hidden) * visibility).clamp(hidden, 1.0)
}

pub(super) fn whole_object_offset(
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

pub(super) fn whole_object_endpoint_offset(spec: sweets_config::WindowAnimationSpec) -> (i32, i32) {
    if spec.effect() == sweets_config::WindowAnimationType::Slide {
        spec.direction().offset(spec.distance())
    } else {
        (0, 0)
    }
}

pub(super) fn transform_layout_rect(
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

fn interpolate_offset(endpoint: (i32, i32), factor: f64) -> (i32, i32) {
    let factor = factor.clamp(0.0, 1.0);
    let interpolate = |value: i32| (f64::from(value) * factor).round() as i32;
    (interpolate(endpoint.0), interpolate(endpoint.1))
}

pub(super) fn transition_damage_bounds(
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

pub(super) fn scale_layout_rect_about(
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

fn positive(rect: LayoutRect) -> bool {
    rect.size.0 > 0 && rect.size.1 > 0
}

fn coordinated_open_membership(
    source: &[ViewId],
    target: &[ViewId],
    pending: &[ViewId],
    covering_ready: bool,
) -> bool {
    covering_ready
        && source.iter().all(|id| target.contains(id))
        && target.iter().any(|id| !source.contains(id))
        && target
            .iter()
            .filter(|id| !source.contains(id))
            .all(|id| pending.contains(id))
}

pub(super) fn expanded(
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
        WindowOpenFade, coordinated_open_membership, opening_geometry_lost,
        scale_layout_rect_about, transition_damage_bounds,
    };
    use crate::{animation::TransitionGeneration, desktop::ViewId, layout::LayoutRect};
    use std::time::Duration;

    fn spec() -> sweets_config::WindowOpenAnimationSpec {
        sweets_config::load_source(
            std::path::Path::new("/test/open.lua"),
            b"sweets.animations({ window_open = { duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
        .expect("valid animation config")
        .animations()
        .window_open()
    }

    fn zoom_spec() -> sweets_config::WindowOpenAnimationSpec {
        sweets_config::load_source(
            std::path::Path::new("/test/open-zoom.lua"),
            b"sweets.animations({ window_open = { type = 'zoom', scale = 0.8, duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
        .expect("valid zoom animation config")
        .animations()
        .window_open()
    }

    fn slide_spec() -> sweets_config::WindowOpenAnimationSpec {
        sweets_config::load_source(
            std::path::Path::new("/test/open-slide.lua"),
            b"sweets.animations({ window_open = { type = 'slide', direction = 'left', distance = 48, duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
        .expect("valid slide animation config")
        .animations()
        .window_open()
    }

    fn minimize_zoom_spec() -> sweets_config::WindowAnimationSpec {
        sweets_config::load_source(
            std::path::Path::new("/test/restore-zoom.lua"),
            b"sweets.animations({ window_minimize = { type = 'zoom', scale = 0.7, duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
        .expect("valid restore zoom animation config")
        .animations()
        .window_minimize()
    }

    #[test]
    fn first_accepted_frame_is_invisible_then_reaches_exact_endpoint() {
        let mut open = WindowOpenFade::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            LayoutRect::new((10, 20), (100, 80)),
            LayoutRect::new((12, 22), (96, 76)),
            spec(),
        );
        assert!(open.prepare(Duration::ZERO));
        assert_eq!(open.scene_sample().fade, 0.0);
        assert_eq!(open.scene_sample().scale, 1.0);
        assert!(!open.accept());
        assert!(open.prepare(Duration::from_millis(50)));
        assert!((open.scene_sample().fade - 0.5).abs() < f32::EPSILON);
        assert!(!open.accept());
        assert!(open.prepare(Duration::from_millis(100)));
        assert_eq!(open.scene_sample().fade, 1.0);
        assert!(open.accept());
    }

    #[test]
    fn opening_handoff_waits_for_first_accepted_frame() {
        let mut open = WindowOpenFade::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            LayoutRect::new((10, 20), (100, 80)),
            LayoutRect::new((12, 22), (96, 76)),
            zoom_spec(),
        );

        assert!(!open.is_materialized());
        assert!(open.prepare(Duration::ZERO));
        assert!(!open.is_materialized());
        assert!(!open.accept());
        assert!(open.is_materialized());
    }

    #[test]
    fn rapid_map_shortens_opening_without_restarting_or_extending() {
        let mut open = WindowOpenFade::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            LayoutRect::new((10, 20), (100, 80)),
            LayoutRect::new((12, 22), (96, 76)),
            zoom_spec(),
        );

        assert!(open.prepare(Duration::ZERO));
        assert!(!open.accept());
        assert!(open.prepare(Duration::from_millis(50)));
        assert!(!open.accept());
        let accepted = open.accepted_fade;
        open.request_rapid_handoff();

        assert!(open.prepare(Duration::from_millis(50)));
        assert_eq!(open.scene_sample().fade, accepted);
        assert!(!open.accept());
        assert!(open.prepare(Duration::from_millis(60)));
        assert!(!open.accept());
        open.request_rapid_handoff();
        assert!(open.prepare(Duration::from_millis(74)));
        assert_eq!(open.scene_sample().fade, 1.0);
        assert!(open.accept());
    }

    #[test]
    fn deferred_map_keeps_the_opening_endpoint_authoritative() {
        let outer = LayoutRect::new((10, 20), (100, 80));
        let content = LayoutRect::new((12, 22), (96, 76));
        let logical_after_map = Some((
            LayoutRect::new((10, 20), (50, 80)),
            LayoutRect::new((12, 22), (46, 76)),
        ));
        let opening_endpoint = Some((outer, content));

        assert!(opening_geometry_lost(
            logical_after_map,
            opening_endpoint,
            false
        ));
        assert!(!opening_geometry_lost(
            logical_after_map,
            opening_endpoint,
            true
        ));
        assert!(!opening_geometry_lost(
            opening_endpoint,
            opening_endpoint,
            false
        ));
    }

    #[test]
    fn zoom_uses_one_uniform_centered_sample_and_exact_endpoint() {
        let mut open = WindowOpenFade::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            LayoutRect::new((10, 20), (100, 80)),
            LayoutRect::new((12, 22), (96, 76)),
            zoom_spec(),
        );
        assert!(open.prepare(Duration::ZERO));
        let source = open.scene_sample();
        assert_eq!(source.fade, 0.0);
        assert_eq!(source.scale, 0.8);
        assert_eq!(source.geometry_outer, LayoutRect::new((20, 28), (80, 64)));
        assert_eq!(source.geometry_content, LayoutRect::new((22, 30), (76, 60)));
        assert!(!open.accept());

        assert!(open.prepare(Duration::from_millis(50)));
        let midpoint = open.scene_sample();
        assert!((midpoint.fade - 0.5).abs() < f32::EPSILON);
        assert!((midpoint.scale - 0.9).abs() < f64::EPSILON);
        assert_eq!(midpoint.geometry_outer, LayoutRect::new((15, 24), (90, 72)));
        assert!(!open.accept());
        let interrupted = open.accepted_presentation();
        assert_eq!(interrupted.outer, midpoint.geometry_outer);
        assert_eq!(interrupted.content, midpoint.geometry_content);
        assert!((interrupted.fade - midpoint.fade).abs() < f32::EPSILON);
        assert!((interrupted.scale - midpoint.scale).abs() < f64::EPSILON);

        assert!(open.prepare(Duration::from_millis(100)));
        let endpoint = open.scene_sample();
        assert_eq!(endpoint.fade, 1.0);
        assert_eq!(endpoint.scale, 1.0);
        assert_eq!(
            endpoint.geometry_outer,
            LayoutRect::new((10, 20), (100, 80))
        );
        assert!(open.accept());
    }

    #[test]
    fn incompatible_restore_uses_the_configured_minimize_hidden_pose() {
        let mut restore = WindowOpenFade::new_restore(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            LayoutRect::new((10, 20), (100, 80)),
            LayoutRect::new((12, 22), (96, 76)),
            minimize_zoom_spec(),
        );
        assert!(restore.is_restore());
        assert!(restore.prepare(Duration::ZERO));
        let source = restore.scene_sample();
        assert_eq!(source.fade, 0.0);
        assert!((source.scale - 0.7).abs() < f64::EPSILON);
        assert_eq!(source.geometry_outer, LayoutRect::new((25, 32), (70, 56)));
        assert!(!restore.accept());

        assert!(restore.prepare(Duration::from_millis(100)));
        let endpoint = restore.scene_sample();
        assert_eq!(endpoint.fade, 1.0);
        assert_eq!(endpoint.scale, 1.0);
        assert_eq!(
            endpoint.geometry_outer,
            LayoutRect::new((10, 20), (100, 80))
        );
        assert!(restore.accept());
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
    fn slide_translates_the_complete_object_without_resizing() {
        let mut open = WindowOpenFade::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            LayoutRect::new((10, 20), (100, 80)),
            LayoutRect::new((12, 22), (96, 76)),
            slide_spec(),
        );
        assert!(open.prepare(Duration::ZERO));
        let source = open.scene_sample();
        assert_eq!(source.offset, (-48, 0));
        assert_eq!(source.scale, 1.0);
        assert_eq!(source.geometry_outer, LayoutRect::new((-38, 20), (100, 80)));
        assert_eq!(
            source.geometry_content,
            LayoutRect::new((-36, 22), (96, 76))
        );
        assert!(!open.accept());

        assert!(open.prepare(Duration::from_millis(50)));
        let midpoint = open.scene_sample();
        assert_eq!(midpoint.offset, (-24, 0));
        assert_eq!(
            midpoint.geometry_outer,
            LayoutRect::new((-14, 20), (100, 80))
        );
        assert_eq!(
            midpoint.geometry_content,
            LayoutRect::new((-12, 22), (96, 76))
        );
        assert!(!open.accept());
        let interrupted = open.accepted_handoff();
        assert!(interrupted.interrupted_opening);
        assert_eq!(interrupted.outer, midpoint.geometry_outer);
        assert_eq!(interrupted.offset, midpoint.offset);

        assert!(open.prepare(Duration::from_millis(100)));
        let endpoint = open.scene_sample();
        assert_eq!(endpoint.offset, (0, 0));
        assert_eq!(
            endpoint.geometry_outer,
            LayoutRect::new((10, 20), (100, 80))
        );
        assert!(open.accept());
    }

    #[test]
    fn slide_damage_covers_the_complete_swept_extent() {
        assert_eq!(
            transition_damage_bounds(LayoutRect::new((10, 20), (100, 80)), (-48, 0), 8),
            smithay::utils::Rectangle::new((-46, 12).into(), (164, 96).into())
        );
    }

    #[test]
    fn topology_admission_requires_only_ready_first_map_additions() {
        let first = ViewId::for_test(1);
        let second = ViewId::for_test(2);
        let third = ViewId::for_test(3);
        assert!(coordinated_open_membership(
            &[first],
            &[second, first],
            &[second],
            true,
        ));
        assert!(!coordinated_open_membership(
            &[first],
            &[second, first],
            &[second],
            false,
        ));
        assert!(!coordinated_open_membership(
            &[first],
            &[second, first],
            &[third],
            true,
        ));
        assert!(!coordinated_open_membership(
            &[first, third],
            &[second, first],
            &[second],
            true,
        ));
    }
}
