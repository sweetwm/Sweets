//! ownership policy for a window arriving on screen

use std::time::Duration;

use smithay::wayland::compositor::Barrier;

use crate::{animation::TransitionGeneration, desktop::ViewId, layout::LayoutRect};

use super::{
    motion::positive,
    visibility::{ResolvedVisibility, VisibilitySceneSample, WindowVisibilityFade},
};

use crate::shell::{
    SceneBlur, ShellState, appearance::effect::RetainedProtocolBlurs, hit_test::SceneDamage,
};

pub(in crate::shell) struct OpeningPresentation {
    output_name: String,
    content: LayoutRect,
    /// true when this is a window returning from fully minimized rather than
    /// one being mapped, which selects the configured family and its pose
    restore: bool,
    fade: WindowVisibilityFade,
    protocol_blurs: RetainedProtocolBlurs,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::shell) struct OpenFadeSceneSample {
    pub(in crate::shell) generation: TransitionGeneration,
    pub(in crate::shell) outer: LayoutRect,
    pub(in crate::shell) content: LayoutRect,
    pub(in crate::shell) geometry_outer: LayoutRect,
    pub(in crate::shell) fade: f32,
    pub(in crate::shell) visibility: f32,
    pub(in crate::shell) scale: f64,
    pub(in crate::shell) offset: (i32, i32),
    pub(in crate::shell) effect: sweets_config::WindowAnimationType,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::shell) struct OpenAcceptedPresentation {
    pub(in crate::shell) fade: f32,
    pub(in crate::shell) scale: f64,
    pub(in crate::shell) residual: super::resize::ResizeResidual,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::shell) struct OpenCloseHandoff {
    pub(in crate::shell) alpha: f32,
    /// where the close starts, below 1.0 only after a shader opening, whose
    /// progress is in its pixels rather than an alpha
    pub(in crate::shell) visibility: f32,
    pub(in crate::shell) outer: LayoutRect,
    pub(in crate::shell) content: LayoutRect,
    pub(in crate::shell) anchor: LayoutRect,
    pub(in crate::shell) scale: f64,
    pub(in crate::shell) offset: (i32, i32),
}

impl OpeningPresentation {
    fn new(
        generation: TransitionGeneration,
        output_name: String,
        outer: LayoutRect,
        content: LayoutRect,
        spec: ResolvedVisibility,
        restore: bool,
    ) -> Self {
        let fade =
            WindowVisibilityFade::entering(generation, outer, spec).with_transform_overshoot();
        Self {
            output_name,
            content,
            restore,
            fade,
            protocol_blurs: RetainedProtocolBlurs::default(),
        }
    }

    pub(in crate::shell) const fn is_restore(&self) -> bool {
        self.restore
    }

    pub(in crate::shell) fn generation(&self) -> TransitionGeneration {
        self.fade.generation()
    }

    pub(in crate::shell) fn output_name(&self) -> &str {
        &self.output_name
    }

    const fn outer(&self) -> LayoutRect {
        self.fade.outer()
    }

    const fn content(&self) -> LayoutRect {
        self.content
    }

    fn effect(&self) -> sweets_config::WindowAnimationType {
        self.fade.effect()
    }

    /// true when this opening draws its window away from its layout rectangle,
    /// which is what hit testing cannot invert
    pub(in crate::shell) fn is_transformed(&self) -> bool {
        self.effect() != sweets_config::WindowAnimationType::Fade
    }

    pub(in crate::shell) fn retained_protocol_blurs(
        &self,
        candidate: Vec<SceneBlur>,
        live_alpha: Option<f32>,
    ) -> Vec<SceneBlur> {
        self.protocol_blurs.resolve(candidate, live_alpha)
    }

    fn has_pending(&self) -> bool {
        self.fade.has_pending()
    }

    fn prepare(&mut self, sampled_at: Duration) -> bool {
        self.fade.prepare(sampled_at)
    }

    fn accept(&mut self) -> bool {
        self.fade.accept()
    }

    fn is_materialized(&self) -> bool {
        self.fade.is_materialized()
    }

    fn scene_sample(&self) -> OpenFadeSceneSample {
        self.project(self.fade.scene_sample())
    }

    fn project(&self, sample: VisibilitySceneSample) -> OpenFadeSceneSample {
        OpenFadeSceneSample {
            generation: sample.generation,
            outer: sample.outer,
            content: self.content,
            geometry_outer: sample.geometry_outer,
            fade: sample.alpha,
            visibility: sample.visibility,
            scale: sample.scale,
            offset: sample.offset,
            effect: sample.effect,
        }
    }

    fn accepted_presentation(&self) -> OpenAcceptedPresentation {
        let accepted = self.fade.accepted_sample();
        OpenAcceptedPresentation {
            fade: accepted.alpha,
            scale: accepted.scale,
            residual: super::resize::ResizeResidual::new(accepted.scale, accepted.offset),
        }
    }

    fn accepted_handoff(&self) -> OpenCloseHandoff {
        let accepted = self.fade.accepted_sample();
        let shaded = accepted.effect == sweets_config::WindowAnimationType::Shader;
        OpenCloseHandoff {
            alpha: if shaded { 1.0 } else { accepted.alpha },
            visibility: if shaded { accepted.visibility } else { 1.0 },
            outer: accepted.geometry_outer,
            content: self.content,
            anchor: accepted.outer,
            scale: accepted.scale,
            offset: accepted.offset,
        }
    }

    fn damage(&self, special: bool) -> Option<SceneDamage> {
        self.fade.damage(&self.output_name, special)
    }
}

impl ShellState {
    pub(in crate::shell) fn mark_initial_open_fade(&mut self, id: ViewId) {
        let spec = self.animations.window_open();
        let eligible = self.window_lifecycle_animations_enabled()
            && spec.enabled()
            && self.desktop.is_visible(id);
        if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
            view.pending_open_fade = eligible;
            view.pending_restore_fade = false;
            view.pending_restore_barrier = None;
        }
    }

    pub(in crate::shell) fn begin_ready_open_fades(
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
        let desktop = &self.desktop;
        let coordinated = coordinated_open_membership(
            source_order,
            target_order,
            &pending,
            covering_ready,
            |id| desktop.is_mapped_on_visible_workspace(id),
        );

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
        let animations_enabled = self.window_lifecycle_animations_enabled();
        for view in &mut self.views {
            // Other mapped views may belong to a queued round.
            if added.contains(&view.id()) {
                view.pending_open_fade = false;
            }
            if view.pending_restore_barrier.as_ref() == Some(barrier) {
                view.pending_restore_fade = false;
                view.pending_restore_barrier = None;
            }
        }
        if !coordinated || !animations_enabled {
            if !added.is_empty() {
                tracing::debug!(
                    added = ?added,
                    pending = ?pending,
                    coordinated,
                    covering_ready,
                    animations_enabled,
                    "window opening skipped because the round is not a coordinated first map"
                );
            }
            return false;
        }

        let mut started = reversed.len();
        for id in &added {
            if reversed.contains(id) {
                continue;
            }
            let restoring = restore_ids.contains(id);
            if restoring && !self.window_animations_enabled() {
                continue;
            }
            // one member's rule never decides whether the whole round is coordinated
            let family = if restoring {
                sweets_config::WindowAnimationFamily::Minimize
            } else {
                sweets_config::WindowAnimationFamily::Open
            };
            let Some((spec, from_rule)) = self.view_animation_spec(
                *id,
                family,
                if restoring { restore_spec } else { open_spec },
            ) else {
                tracing::debug!(
                    ?id,
                    restore = restoring,
                    "window opening skipped because a window rule turned its animations off"
                );
                continue;
            };
            let Some((outer, content, output_name)) =
                self.presented_view_target(*id)
                    .and_then(|(outer, content)| {
                        Some((outer, content, self.presented_output_name(*id)?.to_owned()))
                    })
            else {
                tracing::debug!(
                    ?id,
                    "window opening skipped because it has no presented target"
                );
                continue;
            };
            if !positive(outer) || !positive(content) {
                tracing::debug!(
                    ?id,
                    output = output_name,
                    ?outer,
                    ?content,
                    "window opening skipped because its presented rectangle is unusable"
                );
                continue;
            }
            let resolved = self.resolve_visibility(spec, outer, &output_name, *id);
            let generation = self.next_generation();
            let spec = resolved.spec();
            // a resolved direction cannot say where it came from, and a report
            // is usually about a window entering from an edge nobody named
            tracing::debug!(
                ?id,
                output = output_name,
                generation = generation.get(),
                restore = restoring,
                rule_style = from_rule,
                effect = spec.effect().name(),
                slide_fades = spec.slide_fades(),
                direction = resolved.direction().name(),
                origin = resolved.resolution().name("slot"),
                distance = resolved.distance().value(),
                distance_origin = spec.distance().kind(),
                "started a window opening"
            );
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == *id) {
                view.open = Some(OpeningPresentation::new(
                    generation,
                    output_name,
                    outer,
                    content,
                    resolved,
                    restoring,
                ));
                started += 1;
            }
        }
        started == added.len()
    }

    fn opening_is_still_drawn(&self, id: ViewId) -> bool {
        self.desktop.is_visible(id)
            || self.presentation_order().any(|candidate| candidate == id)
            || self.retained_background_geometry(id).is_some()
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
                let open = view.open.as_ref()?;
                if open.output_name() != output_name {
                    return None;
                }
                let drawn = self.opening_is_still_drawn(view.id());
                let presented_output = self.presented_output_name(view.id());
                let presented = self.presented_target(view.id());
                let expected = Some((open.outer(), open.content()));
                let invalid =
                    !drawn || presented_output != Some(output_name) || presented != expected;
                invalid.then_some(view.id())
            })
            .collect::<Vec<_>>();
        let retired = !invalid.is_empty();
        for id in invalid {
            let presented_output = self.presented_output_name(id);
            let presented = self.presented_target(id);
            let expected = self
                .views
                .iter()
                .find(|view| view.id() == id)
                .and_then(|view| view.open.as_ref())
                .map(|open| (open.outer(), open.content()));
            tracing::debug!(
                ?id,
                output_name,
                drawn = self.opening_is_still_drawn(id),
                ?presented_output,
                ?presented,
                ?expected,
                "retiring an opening presentation whose ownership geometry changed"
            );
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.open = None;
            }
        }
        if retired {
            self.prune_relayout_batch();
        }
        let mut prepared = false;
        for view in &mut self.views {
            if let Some(open) = &mut view.open
                && open.output_name() == output_name
            {
                prepared |= open.prepare(sampled_at);
            }
        }
        prepared
    }

    pub(crate) fn accept_window_open_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.views.iter().any(|view| {
            view.open
                .as_ref()
                .is_some_and(|open| open.output_name() == output_name && open.has_pending())
        });
        let completed = self
            .views
            .iter_mut()
            .filter_map(|view| {
                let id = view.id();
                let open = view.open.as_mut()?;
                if open.output_name() != output_name || !open.accept() {
                    return None;
                }
                Some(id)
            })
            .collect::<Vec<_>>();
        for id in completed {
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.open = None;
            }
        }
        // retain-only round retires with the last opening that paces it
        self.prune_relayout_batch();
        // queued captures resume after every geometry owner accepts the rendered frame
        accepted
    }

    pub(in crate::shell) fn opening_presentations_are_materialized(&self) -> bool {
        self.views
            .iter()
            .filter_map(|view| view.open.as_ref())
            .all(OpeningPresentation::is_materialized)
    }

    pub(in crate::shell) fn opening_presentation_is_active(&self) -> bool {
        self.views.iter().any(|view| view.open.is_some())
    }

    pub(crate) fn window_open_paces_output(&self, output_name: &str) -> bool {
        self.views.iter().any(|view| {
            view.open
                .as_ref()
                .is_some_and(|open| open.output_name() == output_name)
        })
    }

    pub(crate) fn settle_window_open_fades(&mut self) -> bool {
        let changed = self
            .views
            .iter()
            .any(|view| view.pending_open_fade || view.pending_restore_fade || view.open.is_some());
        for view in &mut self.views {
            view.pending_open_fade = false;
            view.pending_restore_fade = false;
            view.pending_restore_barrier = None;
            view.open = None;
        }
        if changed {
            self.prune_relayout_batch();
        }
        changed
    }

    pub(in crate::shell) fn settle_window_restore_fades(&mut self) -> bool {
        let mut changed = false;
        for view in &mut self.views {
            if view.pending_restore_fade {
                view.pending_restore_fade = false;
                view.pending_restore_barrier = None;
                changed = true;
            }
            if view
                .open
                .as_ref()
                .is_some_and(OpeningPresentation::is_restore)
            {
                view.open = None;
                changed = true;
            }
        }
        changed
    }

    pub(in crate::shell) fn open_fade_scene_sample(
        &self,
        id: ViewId,
    ) -> Option<OpenFadeSceneSample> {
        self.views
            .iter()
            .find(|view| view.id() == id)?
            .open
            .as_ref()
            .map(OpeningPresentation::scene_sample)
    }

    /// the sample a round superseding this opening starts from
    pub(in crate::shell) fn open_accepted_presentation(
        &self,
        id: ViewId,
    ) -> Option<OpenAcceptedPresentation> {
        self.views
            .iter()
            .find(|view| view.id() == id)?
            .open
            .as_ref()
            .map(OpeningPresentation::accepted_presentation)
    }

    pub(in crate::shell) fn open_fade_damage(&self, id: ViewId) -> Option<SceneDamage> {
        let view = self.views.iter().find(|view| view.id() == id)?;
        view.open.as_ref()?.damage(self.presented_is_special(id))
    }

    pub(in crate::shell) fn take_open_fade_for_close(&mut self, id: ViewId) -> OpenCloseHandoff {
        let empty = LayoutRect::new((0, 0), (0, 0));
        let output_name = self.presented_output_name(id).map(str::to_owned);
        let live = self
            .views
            .iter()
            .find(|view| view.id() == id)
            .and_then(|view| view.motion.as_ref())
            .filter(|motion| output_name.as_deref() == Some(motion.output_name()))
            .map(super::motion::GeometryMotion::accepted_presentation);
        let held = self
            .presented_drawn(id)
            .map(|drawn| (drawn.outer, drawn.content))
            .or_else(|| self.presented_target(id));
        let (outer, content) = live.or(held).unwrap_or_else(|| {
            (
                self.desktop.target(id).unwrap_or(empty),
                self.desktop.content_target(id).unwrap_or(empty),
            )
        });
        let fallback = OpenCloseHandoff {
            alpha: 1.0,
            visibility: 1.0,
            outer,
            content,
            anchor: outer,
            scale: 1.0,
            offset: (0, 0),
        };
        let Some(view) = self.views.iter_mut().find(|view| view.id() == id) else {
            return fallback;
        };
        view.pending_open_fade = false;
        view.pending_restore_fade = false;
        view.pending_restore_barrier = None;
        view.open
            .take()
            .map_or(fallback, |open| open.accepted_handoff())
    }
}

fn coordinated_open_membership(
    source: &[ViewId],
    target: &[ViewId],
    pending: &[ViewId],
    covering_ready: bool,
    occluded: impl Fn(ViewId) -> bool,
) -> bool {
    covering_ready
        && source
            .iter()
            .filter(|id| !target.contains(id))
            .all(|id| occluded(*id))
        && target.iter().any(|id| !source.contains(id))
        && target
            .iter()
            .filter(|id| !source.contains(id))
            .all(|id| pending.contains(id))
}

#[cfg(test)]
mod tests {
    use super::{OpeningPresentation, ResolvedVisibility, coordinated_open_membership};
    use crate::shell::transition::resize::{ResizeGeometry, ResizeResidual};
    use crate::{animation::TransitionGeneration, desktop::ViewId, layout::LayoutRect};
    use std::time::Duration;

    fn outer() -> LayoutRect {
        LayoutRect::new((10, 20), (100, 80))
    }

    /// these specs all write their distance, so the measurement is inert and
    /// the object stands in for its own output
    fn resolved(spec: sweets_config::WindowAnimationSpec) -> ResolvedVisibility {
        ResolvedVisibility::measured(
            spec,
            outer(),
            outer(),
            outer(),
            outer(),
            crate::layout::SlideTie::Horizontal,
        )
    }

    fn opening(spec: sweets_config::WindowAnimationSpec) -> OpeningPresentation {
        OpeningPresentation::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            outer(),
            LayoutRect::new((12, 22), (96, 76)),
            resolved(spec),
            false,
        )
    }

    fn projected(scale: f64, offset: (i32, i32)) -> ResizeGeometry {
        ResizeResidual::new(scale, offset).applied(ResizeGeometry {
            outer: LayoutRect::new((10, 20), (100, 80)),
            content: LayoutRect::new((12, 22), (96, 76)),
        })
    }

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
        let mut open = opening(spec());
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
        let mut open = opening(zoom_spec());

        assert!(!open.is_materialized());
        assert!(open.prepare(Duration::ZERO));
        assert!(!open.is_materialized());
        assert!(!open.accept());
        assert!(open.is_materialized());
    }

    #[test]
    fn zoom_uses_one_uniform_centered_sample_and_exact_endpoint() {
        let mut open = opening(zoom_spec());
        assert!(open.prepare(Duration::ZERO));
        let source = open.scene_sample();
        assert_eq!(source.fade, 0.0);
        assert_eq!(source.scale, 0.8);
        assert_eq!(source.geometry_outer, LayoutRect::new((20, 28), (80, 64)));
        let projected_source = projected(source.scale, source.offset);
        assert_eq!(projected_source.outer, source.geometry_outer);
        assert_eq!(
            projected_source.content,
            LayoutRect::new((22, 30), (76, 60))
        );
        assert!(!open.accept());

        assert!(open.prepare(Duration::from_millis(50)));
        let midpoint = open.scene_sample();
        assert!((midpoint.fade - 0.5).abs() < f32::EPSILON);
        assert!((midpoint.scale - 0.9).abs() < f64::EPSILON);
        assert_eq!(midpoint.geometry_outer, LayoutRect::new((15, 24), (90, 72)));
        assert!(!open.accept());
        let interrupted = open.accepted_presentation();
        let pose = interrupted.residual.applied(ResizeGeometry {
            outer: LayoutRect::new((10, 20), (100, 80)),
            content: LayoutRect::new((12, 22), (96, 76)),
        });
        assert_eq!(pose.outer, midpoint.geometry_outer);
        assert_eq!(
            pose.content,
            projected(midpoint.scale, midpoint.offset).content
        );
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
    fn zoom_back_curve_carries_enlarged_accepted_pose_into_close_and_relayout() {
        let spec = sweets_config::load_source(std::path::Path::new("/test/back-open.lua"),
            b"sweets.animations({ window_open = { type = 'zoom', scale = 0.8, duration = 100, curve = { 0.34, 1.56, 0.64, 1 } } })")
            .expect("valid back curve").animations().window_open();
        let mut open = opening(spec);
        assert!(open.prepare(Duration::ZERO));
        assert!(!open.accept());
        assert!(open.prepare(Duration::from_millis(50)));
        let pose = open.scene_sample();
        assert!((pose.scale - 1.017_480_1).abs() < 1e-6);
        assert_eq!(pose.fade, 1.0);
        assert!(pose.geometry_outer.size.0 > outer().size.0);
        assert!(
            !open.accept(),
            "crossing full size does not end the timeline"
        );
        assert!(open.prepare(Duration::from_millis(75)));
        let handoff = open.accepted_handoff();
        assert_eq!(handoff.scale, pose.scale);
        assert_eq!(handoff.outer, pose.geometry_outer);
        assert_eq!(
            open.accepted_presentation()
                .residual
                .applied(ResizeGeometry {
                    outer: outer(),
                    content: open.content,
                })
                .outer,
            pose.geometry_outer
        );
        assert!(!open.accept());
        assert!(open.prepare(Duration::from_millis(100)));
        assert_eq!(open.scene_sample().scale, 1.0);
        assert!(open.accept());
    }

    #[test]
    fn an_interrupted_fade_contributes_its_alpha_and_its_endpoint_geometry() {
        let mut open = opening(spec());
        assert!(open.prepare(Duration::ZERO));
        assert!(!open.accept());
        assert!(open.prepare(Duration::from_millis(50)));
        assert!(!open.accept());

        let interrupted = open.accepted_presentation();
        assert!(interrupted.residual.is_identity());
        assert!((interrupted.scale - 1.0).abs() < f64::EPSILON);
        assert!((interrupted.fade - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn incompatible_restore_uses_the_configured_minimize_hidden_pose() {
        let mut restore = OpeningPresentation::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            LayoutRect::new((10, 20), (100, 80)),
            LayoutRect::new((12, 22), (96, 76)),
            resolved(minimize_zoom_spec()),
            true,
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
    fn fresh_restore_preserves_back_curve_travel_and_finishes_at_exact_pose() {
        for effect in ["zoom", "slide", "slide_fade"] {
            let source = format!(
                "sweets.animations({{ window_minimize = {{ type = '{effect}', scale = 0.8, direction = 'left', distance = 48, duration = 100, curve = {{ 0.34, 1.56, 0.64, 1 }} }} }})"
            );
            let spec = sweets_config::load_source(
                std::path::Path::new("/test/restore-back.lua"),
                source.as_bytes(),
            )
            .expect("valid minimize policy")
            .animations()
            .window_minimize();
            let mut restore = OpeningPresentation::new(
                TransitionGeneration::FIRST,
                "test".to_owned(),
                outer(),
                outer(),
                resolved(spec),
                true,
            );
            assert!(restore.is_restore());
            assert!(restore.prepare(Duration::ZERO));
            assert!(!restore.accept());
            assert!(restore.prepare(Duration::from_millis(50)));
            let pose = restore.scene_sample();
            if effect == "zoom" {
                assert!((pose.scale - 1.017_480_1).abs() < 1e-6);
            } else {
                assert_eq!(pose.offset, (4, 0));
            }
            assert_eq!(pose.fade, 1.0);
            assert!(!restore.accept(), "overshoot does not finish restore early");
            assert!(restore.prepare(Duration::from_millis(100)));
            assert_eq!(restore.scene_sample().scale, 1.0);
            assert_eq!(restore.scene_sample().offset, (0, 0));
            assert!(restore.accept());
        }
    }

    #[test]
    fn slide_translates_the_complete_object_without_resizing() {
        let mut open = opening(slide_spec());
        assert!(open.prepare(Duration::ZERO));
        let source = open.scene_sample();
        assert_eq!(source.offset, (-48, 0));
        assert_eq!(source.scale, 1.0);
        assert_eq!(source.geometry_outer, LayoutRect::new((-38, 20), (100, 80)));
        assert_eq!(
            projected(source.scale, source.offset).content,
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
            projected(midpoint.scale, midpoint.offset).content,
            LayoutRect::new((-12, 22), (96, 76))
        );
        assert!(!open.accept());
        let interrupted = open.accepted_handoff();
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
    fn slide_back_curves_preserve_opening_pose_for_close_handoff() {
        for (curve, offset) in [("0.34, 1.56, 0.64, 1", 4), ("0.36, 0, 0.66, -0.56", -52)] {
            let source = format!(
                "sweets.animations({{ window_open = {{ type = 'slide_fade', direction = 'left', distance = 48, duration = 100, curve = {{ {curve} }} }} }})"
            );
            let spec = sweets_config::load_source(
                std::path::Path::new("/test/back-open.lua"),
                source.as_bytes(),
            )
            .expect("valid back curve")
            .animations()
            .window_open();
            let mut open = opening(spec);
            assert!(open.prepare(Duration::ZERO));
            assert!(!open.accept());
            assert!(open.prepare(Duration::from_millis(50)));
            let pose = open.scene_sample();
            assert_eq!(pose.offset, (offset, 0));
            assert!((0.0..=1.0).contains(&pose.fade));
            assert_eq!(pose.scale, 1.0);
            assert!(!open.accept());
            assert!(open.prepare(Duration::from_millis(75)));
            let handoff = open.accepted_handoff();
            assert_eq!(handoff.outer, pose.geometry_outer);
            assert_eq!(handoff.offset, pose.offset);
            assert_eq!(handoff.alpha, pose.fade);
            assert!(!open.accept());
            assert!(open.prepare(Duration::from_millis(100)));
            assert_eq!(open.scene_sample().offset, (0, 0));
            assert!(open.accept());
        }
    }

    #[test]
    fn topology_admission_requires_only_ready_first_map_additions() {
        let first = ViewId::for_test(1);
        let second = ViewId::for_test(2);
        let third = ViewId::for_test(3);
        let removed = |_: ViewId| false;
        assert!(coordinated_open_membership(
            &[first],
            &[second, first],
            &[second],
            true,
            removed,
        ));
        assert!(!coordinated_open_membership(
            &[first],
            &[second, first],
            &[second],
            false,
            removed,
        ));
        assert!(!coordinated_open_membership(
            &[first],
            &[second, first],
            &[third],
            true,
            removed,
        ));
        assert!(!coordinated_open_membership(
            &[first, third],
            &[second, first],
            &[second],
            true,
            removed,
        ));
    }

    #[test]
    fn topology_admission_accepts_an_occluded_incumbent_leaving() {
        let first = ViewId::for_test(1);
        let second = ViewId::for_test(2);
        assert!(coordinated_open_membership(
            &[first],
            &[second],
            &[second],
            true,
            |id| id == first,
        ));
        // the same shape when the incumbent really did leave the desktop
        assert!(!coordinated_open_membership(
            &[first],
            &[second],
            &[second],
            true,
            |_| false,
        ));
    }
}
