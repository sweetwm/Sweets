use std::time::Duration;

use smithay::backend::renderer::{element::Id, utils::CommitCounter};
use smithay::wayland::compositor::Barrier;

use crate::{
    animation::{AnimationFrameSample, Timeline, TransitionGeneration},
    desktop::ViewId,
    layout::LayoutRect,
};

use super::{
    MinimizePresentation, ShellState, close_fade::CloseFadeSceneSample, hit_test::SceneDamage,
};

const MAX_RUNNING_MINIMIZES_PER_OUTPUT: usize = 32;

fn admit_minimize_animation(transaction_active: bool, destination_materialized: bool) -> bool {
    !transaction_active && destination_materialized
}

#[derive(Clone, Copy, Debug)]
struct PendingMinimizeSample {
    frame: AnimationFrameSample,
    alpha: f32,
    scale: f64,
    offset: (i32, i32),
    endpoint: bool,
}

#[derive(Clone, Copy, Debug)]
enum MinimizePhase {
    WaitingMinimize,
    SourceMinimize,
    Running { timeline: Timeline, restoring: bool },
    WaitingRestore,
    SourceRestore,
}

pub(super) struct WindowMinimizeFade {
    generation: TransitionGeneration,
    outer: LayoutRect,
    accepted_alpha: f32,
    accepted_scale: f64,
    accepted_offset: (i32, i32),
    pending: Option<PendingMinimizeSample>,
    phase: MinimizePhase,
    spec: sweets_config::WindowAnimationSpec,
    damage_id: Id,
    damage_commit: CommitCounter,
}

impl WindowMinimizeFade {
    pub(super) fn generation(&self) -> TransitionGeneration {
        self.generation
    }

    pub(super) fn new(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: sweets_config::WindowAnimationSpec,
    ) -> Self {
        Self {
            generation,
            outer,
            accepted_alpha: 1.0,
            accepted_scale: 1.0,
            accepted_offset: (0, 0),
            pending: None,
            phase: MinimizePhase::WaitingMinimize,
            spec,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
        }
    }

    fn begin_minimize(&mut self) -> bool {
        if !matches!(self.phase, MinimizePhase::WaitingMinimize) {
            return false;
        }
        self.phase = MinimizePhase::SourceMinimize;
        true
    }

    fn hold_for_restore(&mut self) {
        self.pending = None;
        self.phase = MinimizePhase::WaitingRestore;
    }

    fn hold_for_minimize(&mut self) {
        self.pending = None;
        self.phase = MinimizePhase::WaitingMinimize;
    }

    fn begin_restore(&mut self) -> bool {
        if !matches!(self.phase, MinimizePhase::WaitingRestore) {
            return false;
        }
        self.phase = MinimizePhase::SourceRestore;
        true
    }

    pub(super) fn prepare(&mut self, sampled_at: Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (alpha, endpoint) = match self.phase {
            MinimizePhase::WaitingMinimize | MinimizePhase::WaitingRestore => return false,
            MinimizePhase::SourceMinimize | MinimizePhase::SourceRestore => {
                (self.accepted_alpha, false)
            }
            MinimizePhase::Running {
                timeline,
                restoring,
            } => (
                timeline
                    .bounded_value(sampled_at)
                    .unwrap_or(if restoring { 1.0 } else { 0.0 }) as f32,
                timeline.is_done(sampled_at),
            ),
        };
        self.damage_commit.increment();
        self.pending = Some(PendingMinimizeSample {
            frame: AnimationFrameSample::new(self.generation, sampled_at),
            alpha: alpha.clamp(0.0, 1.0),
            scale: super::open_fade::whole_object_scale(self.spec, f64::from(alpha)),
            offset: super::open_fade::whole_object_offset(self.spec, f64::from(alpha)),
            endpoint,
        });
        true
    }

    /// Returns true once either hidden or restored endpoint is accepted.
    pub(super) fn accept(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        if pending.frame.generation() != self.generation {
            return false;
        }
        self.accepted_alpha = pending.alpha;
        self.accepted_scale = pending.scale;
        self.accepted_offset = pending.offset;
        let target = match self.phase {
            MinimizePhase::SourceMinimize => Some((0.0, false)),
            MinimizePhase::SourceRestore => Some((1.0, true)),
            MinimizePhase::Running { restoring, .. } if pending.endpoint => {
                self.accepted_alpha = if restoring { 1.0 } else { 0.0 };
                self.accepted_scale =
                    super::open_fade::whole_object_scale(self.spec, f64::from(self.accepted_alpha));
                self.accepted_offset = super::open_fade::whole_object_offset(
                    self.spec,
                    f64::from(self.accepted_alpha),
                );
                return true;
            }
            _ => None,
        };
        let Some((target, restoring)) = target else {
            return false;
        };
        let timeline = Timeline::from_config(
            true,
            f64::from(self.accepted_alpha),
            target,
            pending.frame.sampled_at(),
            self.spec.animation(),
        )
        .ok()
        .flatten();
        if let Some(timeline) = timeline {
            self.phase = MinimizePhase::Running {
                timeline,
                restoring,
            };
            false
        } else {
            self.accepted_alpha = target as f32;
            self.accepted_scale =
                super::open_fade::whole_object_scale(self.spec, f64::from(self.accepted_alpha));
            self.accepted_offset =
                super::open_fade::whole_object_offset(self.spec, f64::from(self.accepted_alpha));
            true
        }
    }

    pub(super) fn is_waiting(&self) -> bool {
        matches!(
            self.phase,
            MinimizePhase::WaitingMinimize | MinimizePhase::WaitingRestore
        )
    }

    pub(super) fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    fn is_waiting_restore(&self) -> bool {
        matches!(self.phase, MinimizePhase::WaitingRestore)
    }

    fn is_waiting_minimize(&self) -> bool {
        matches!(self.phase, MinimizePhase::WaitingMinimize)
    }

    fn scene_sample(&self) -> CloseFadeSceneSample {
        let (alpha, scale, offset) = self.pending.map_or(
            (
                self.accepted_alpha,
                self.accepted_scale,
                self.accepted_offset,
            ),
            |sample| (sample.alpha, sample.scale, sample.offset),
        );
        CloseFadeSceneSample {
            generation: self.generation,
            outer: self.outer,
            geometry_outer: super::open_fade::transform_layout_rect(
                self.outer, self.outer, scale, offset,
            )
            .unwrap_or(self.outer),
            alpha,
            scale,
            offset,
            effect: self.spec.effect(),
        }
    }

    fn damage(&self, output_name: &str, special: bool) -> Option<SceneDamage> {
        self.pending?;
        Some(SceneDamage {
            id: self.damage_id.clone(),
            commit: self.damage_commit,
            geometry: super::open_fade::transition_damage_bounds(
                self.outer,
                super::open_fade::whole_object_endpoint_offset(self.spec),
                crate::rendering::MAX_EXPANDED_RADIUS,
            ),
            output_name: output_name.to_owned(),
            exclusive_output: true,
            special,
        })
    }
}

impl MinimizePresentation {
    pub(super) fn scene_sample(&self) -> CloseFadeSceneSample {
        self.fade.scene_sample()
    }

    fn barrier_is(&self, barrier: &Barrier) -> bool {
        self.barrier.as_ref() == Some(barrier)
    }

    fn covers_removal_at(&self, barrier: &Barrier) -> bool {
        self.barrier_is(barrier) && self.fade.is_waiting_minimize()
    }
}

impl ShellState {
    pub(super) fn detached_minimize_removals(&self, barrier: &Barrier) -> Vec<ViewId> {
        self.minimize_presentations
            .iter()
            .filter(|presentation| presentation.covers_removal_at(barrier))
            .map(|presentation| presentation.view_id)
            .collect()
    }

    pub(super) fn rebind_minimize_transaction(&mut self, from: &Barrier, to: &Barrier) -> bool {
        let mut changed = false;
        for presentation in &mut self.minimize_presentations {
            changed |= super::transaction::rebind_barrier(&mut presentation.barrier, from, to);
        }
        for view in &mut self.views {
            changed |=
                super::transaction::rebind_barrier(&mut view.pending_restore_barrier, from, to);
        }
        changed
    }

    pub(super) fn minimize_animation_is_admitted(&self) -> bool {
        admit_minimize_animation(
            self.resize_transactions.is_active(),
            self.resize_destination_is_materialized(),
        )
    }

    pub(super) fn settle_minimize_transition(&mut self, id: ViewId) -> bool {
        let before = self.minimize_presentations.len();
        self.minimize_presentations
            .retain(|presentation| presentation.view_id != id);
        let mut changed = before != self.minimize_presentations.len();
        if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
            changed |= view.pending_restore_fade || view.pending_restore_barrier.is_some();
            view.pending_restore_fade = false;
            view.pending_restore_barrier = None;
            if view
                .open_fade
                .as_ref()
                .is_some_and(|open| open.is_restore())
            {
                view.open_fade = None;
                changed = true;
            }
        }
        changed
    }

    pub(super) fn begin_minimize_presentation(&mut self, id: ViewId) -> bool {
        let spec = self.animations.window_minimize();
        if !self.animations.enabled()
            || !spec.enabled()
            || spec.duration().is_zero()
            || !self.desktop.is_visible(id)
            || !self.presentation_order().any(|candidate| candidate == id)
        {
            return false;
        }
        if let Some(presentation) = self
            .minimize_presentations
            .iter_mut()
            .find(|presentation| presentation.view_id == id)
        {
            presentation.fade.hold_for_minimize();
            presentation.barrier = None;
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.pending_restore_fade = false;
                view.pending_restore_barrier = None;
            }
            return true;
        }

        let opening = self.take_open_fade_for_close(id);
        self.capture_resize_presentation();
        self.settle_window_movements();
        self.settle_window_resizes();
        let Some(source_rank) = self
            .presentation_order()
            .position(|candidate| candidate == id)
        else {
            return false;
        };
        let Some(output_name) = self.presented_output_name(id).map(str::to_owned) else {
            return false;
        };
        let special = self.presented_is_special(id);
        let Some(effects) = self.capture_closing_visuals(id, &output_name, &opening) else {
            return false;
        };
        if self
            .minimize_presentations
            .iter()
            .filter(|presentation| presentation.output_name == output_name)
            .count()
            >= MAX_RUNNING_MINIMIZES_PER_OUTPUT
        {
            return false;
        }
        let generation = self.next_close_generation;
        self.next_close_generation = self.next_close_generation.next();
        self.minimize_presentations.push(MinimizePresentation {
            view_id: id,
            output_name,
            barrier: None,
            source_rank,
            special,
            effects,
            fade: WindowMinimizeFade::new(generation, opening.outer, spec),
        });
        true
    }

    pub(super) fn mark_restore_fade(&mut self, id: ViewId) -> bool {
        let spec = self.animations.window_minimize();
        let eligible = self.animations.enabled()
            && spec.enabled()
            && !spec.duration().is_zero()
            && self.desktop.is_mapped(id);
        if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
            view.pending_restore_fade = eligible;
            view.pending_restore_barrier = None;
            view.pending_open_fade = false;
        }
        if eligible {
            self.hold_minimize_for_restore(id);
        }
        eligible
    }

    /// Destruction and unmap win over restore and let an owned outgoing image
    /// finish without retaining a waiting state.
    pub(super) fn close_minimize_presentation(&mut self, id: ViewId) -> bool {
        let Some(presentation) = self
            .minimize_presentations
            .iter_mut()
            .find(|presentation| presentation.view_id == id)
        else {
            return false;
        };
        presentation.barrier = None;
        presentation.fade.hold_for_minimize();
        presentation.fade.begin_minimize()
    }

    pub(super) fn settle_window_minimize_fades(&mut self) -> bool {
        let changed = !self.minimize_presentations.is_empty();
        self.minimize_presentations.clear();
        self.settle_window_restore_fades() || changed
    }

    pub(super) fn bind_minimize_transaction(
        &mut self,
        id: ViewId,
        restoring: bool,
        barrier: Barrier,
    ) {
        if restoring
            && let Some(view) = self.views.iter_mut().find(|view| view.id() == id)
            && view.pending_restore_fade
        {
            view.pending_restore_barrier = Some(barrier.clone());
        }
        if let Some(presentation) = self
            .minimize_presentations
            .iter_mut()
            .find(|presentation| presentation.view_id == id)
        {
            presentation.barrier = Some(barrier);
        }
    }

    /// Releases only minimize/restore owners attached to the transaction that
    /// actually produced the now-ready topology. A newer rapid toggle replaces
    /// the owner's barrier, so an older coalesced completion cannot expose it.
    pub(super) fn handoff_ready_minimize_transaction(
        &mut self,
        barrier: &Barrier,
        added: &[ViewId],
        covering_ready: bool,
    ) -> Vec<ViewId> {
        let mut handled_restores = Vec::new();
        let mut running = std::collections::HashMap::<String, usize>::new();
        for presentation in &self.minimize_presentations {
            if !presentation.barrier_is(barrier) && !presentation.fade.is_waiting() {
                *running.entry(presentation.output_name.clone()).or_default() += 1;
            }
        }
        let targets = self
            .views
            .iter()
            .filter_map(|view| {
                Some((
                    view.id(),
                    view.presented_target()?.0,
                    view.presented_output_name()?.to_owned(),
                ))
            })
            .collect::<Vec<_>>();
        self.minimize_presentations.retain_mut(|presentation| {
            if !presentation.barrier_is(barrier) {
                return true;
            }
            presentation.barrier = None;
            if !covering_ready {
                return false;
            }
            if matches!(presentation.fade.phase, MinimizePhase::WaitingMinimize) {
                let count = running.entry(presentation.output_name.clone()).or_default();
                if *count >= MAX_RUNNING_MINIMIZES_PER_OUTPUT || !presentation.fade.begin_minimize()
                {
                    return false;
                }
                *count += 1;
                return true;
            }
            if presentation.fade.is_waiting_restore() && added.contains(&presentation.view_id) {
                let compatible = targets
                    .iter()
                    .find(|(id, _, _)| *id == presentation.view_id)
                    .is_some_and(|(_, outer, output)| {
                        *outer == presentation.fade.outer && *output == presentation.output_name
                    });
                if compatible && presentation.fade.begin_restore() {
                    handled_restores.push(presentation.view_id);
                    return true;
                }
            }
            false
        });
        handled_restores
    }

    pub(super) fn hold_minimize_for_restore(&mut self, id: ViewId) -> bool {
        let Some(presentation) = self
            .minimize_presentations
            .iter_mut()
            .find(|presentation| presentation.view_id == id)
        else {
            return false;
        };
        presentation.fade.hold_for_restore();
        true
    }

    pub(super) fn minimize_fade_damage(&self, view_id: ViewId) -> Option<SceneDamage> {
        let presentation = self
            .minimize_presentations
            .iter()
            .find(|presentation| presentation.view_id == view_id)?;
        presentation
            .fade
            .damage(&presentation.output_name, presentation.special)
    }
}

#[cfg(test)]
mod tests {
    use smithay::wayland::compositor::Barrier;

    use super::{MinimizePresentation, ShellState, WindowMinimizeFade, admit_minimize_animation};
    use crate::{animation::TransitionGeneration, layout::LayoutRect};
    use std::time::Duration;

    fn spec() -> sweets_config::WindowAnimationSpec {
        sweets_config::load_source(
            std::path::Path::new("/test/minimize.lua"),
            b"sweets.animations({ window_minimize = { duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
        .expect("valid animation config")
        .animations()
        .window_minimize()
    }

    fn zoom_spec() -> sweets_config::WindowAnimationSpec {
        sweets_config::load_source(
            std::path::Path::new("/test/minimize-zoom.lua"),
            b"sweets.animations({ window_minimize = { type = 'zoom', scale = 0.8, duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
        .expect("valid minimize zoom config")
        .animations()
        .window_minimize()
    }

    fn slide_spec(direction: &str) -> sweets_config::WindowAnimationSpec {
        let source = format!(
            "sweets.animations({{ window_minimize = {{ type = 'slide', direction = '{direction}', distance = 48, duration = 100, curve = {{ 0, 0, 1, 1 }} }} }})"
        );
        sweets_config::load_source(
            std::path::Path::new("/test/minimize-slide.lua"),
            source.as_bytes(),
        )
        .expect("valid minimize slide config")
        .animations()
        .window_minimize()
    }

    #[test]
    fn minimize_reverses_from_last_accepted_alpha() {
        let mut fade = WindowMinimizeFade::new(
            TransitionGeneration::FIRST,
            LayoutRect::new((10, 20), (100, 80)),
            spec(),
        );
        assert!(fade.begin_minimize());
        assert!(fade.prepare(Duration::ZERO));
        assert_eq!(fade.scene_sample().alpha, 1.0);
        assert!(!fade.accept());
        assert!(fade.prepare(Duration::from_millis(50)));
        assert!((fade.scene_sample().alpha - 0.5).abs() < f32::EPSILON);
        assert!(!fade.accept());

        fade.hold_for_restore();
        assert_eq!(fade.scene_sample().alpha, 0.5);
        assert!(fade.begin_restore());
        assert!(fade.prepare(Duration::from_millis(60)));
        assert_eq!(fade.scene_sample().alpha, 0.5);
        assert!(!fade.accept());
        assert!(fade.prepare(Duration::from_millis(110)));
        assert!((fade.scene_sample().alpha - 0.75).abs() < f32::EPSILON);
        assert!(!fade.accept());
        assert!(fade.prepare(Duration::from_millis(160)));
        assert_eq!(fade.scene_sample().alpha, 1.0);
        assert!(fade.accept());
    }

    #[test]
    fn minimize_waits_for_ready_handoff_and_releases_at_zero() {
        let mut fade = WindowMinimizeFade::new(
            TransitionGeneration::FIRST,
            LayoutRect::new((10, 20), (100, 80)),
            spec(),
        );
        assert!(!fade.prepare(Duration::ZERO));
        assert!(fade.begin_minimize());
        assert!(fade.prepare(Duration::ZERO));
        assert_eq!(fade.scene_sample().alpha, 1.0);
        assert!(!fade.accept());
        assert!(fade.prepare(Duration::from_millis(100)));
        assert_eq!(fade.scene_sample().alpha, 0.0);
        assert!(fade.accept());
    }

    #[test]
    fn minimize_zoom_reverses_every_component_from_the_accepted_sample() {
        let mut fade = WindowMinimizeFade::new(
            TransitionGeneration::FIRST,
            LayoutRect::new((10, 20), (100, 80)),
            zoom_spec(),
        );
        assert!(fade.begin_minimize());
        assert!(fade.prepare(Duration::ZERO));
        assert!(!fade.accept());

        assert!(fade.prepare(Duration::from_millis(50)));
        let midpoint = fade.scene_sample();
        assert!((midpoint.alpha - 0.5).abs() < f32::EPSILON);
        assert!((midpoint.scale - 0.9).abs() < f64::EPSILON);
        assert_eq!(midpoint.geometry_outer, LayoutRect::new((15, 24), (90, 72)));
        assert!(!fade.accept());

        fade.hold_for_restore();
        let held = fade.scene_sample();
        assert_eq!(held.alpha, midpoint.alpha);
        assert_eq!(held.scale, midpoint.scale);
        assert_eq!(held.offset, midpoint.offset);
        assert_eq!(held.geometry_outer, midpoint.geometry_outer);
        assert!(fade.begin_restore());
        assert!(fade.prepare(Duration::from_millis(60)));
        let reversed_source = fade.scene_sample();
        assert_eq!(reversed_source.alpha, midpoint.alpha);
        assert_eq!(reversed_source.scale, midpoint.scale);
        assert_eq!(reversed_source.geometry_outer, midpoint.geometry_outer);
        assert!(!fade.accept());

        assert!(fade.prepare(Duration::from_millis(110)));
        let reverse_midpoint = fade.scene_sample();
        assert!((reverse_midpoint.alpha - 0.75).abs() < f32::EPSILON);
        assert!((reverse_midpoint.scale - 0.95).abs() < f64::EPSILON);
        assert_eq!(
            reverse_midpoint.geometry_outer,
            LayoutRect::new((13, 22), (95, 76))
        );
    }

    #[test]
    fn minimize_slide_uses_one_rigid_pose_for_every_direction() {
        for (direction, endpoint) in [
            ("left", (-48, 0)),
            ("right", (48, 0)),
            ("up", (0, -48)),
            ("down", (0, 48)),
        ] {
            let mut fade = WindowMinimizeFade::new(
                TransitionGeneration::FIRST,
                LayoutRect::new((10, 20), (100, 80)),
                slide_spec(direction),
            );
            assert!(fade.begin_minimize());
            assert!(fade.prepare(Duration::ZERO));
            assert!(!fade.accept());

            assert!(fade.prepare(Duration::from_millis(50)));
            let midpoint = fade.scene_sample();
            assert_eq!(midpoint.offset, (endpoint.0 / 2, endpoint.1 / 2));
            assert_eq!(midpoint.scale, 1.0);
            assert_eq!(
                midpoint.geometry_outer,
                LayoutRect::new((10 + endpoint.0 / 2, 20 + endpoint.1 / 2), (100, 80))
            );
            assert!(!fade.accept());

            fade.hold_for_restore();
            assert_eq!(fade.scene_sample().offset, midpoint.offset);
            assert!(fade.begin_restore());
            assert!(fade.prepare(Duration::from_millis(60)));
            assert_eq!(fade.scene_sample().offset, midpoint.offset);
        }
    }

    #[test]
    fn rapid_retarget_ignores_an_older_transaction_handoff() {
        let old = Barrier::new(false);
        let latest = Barrier::new(false);
        let mut shell = ShellState::default();
        shell.minimize_presentations.push(MinimizePresentation {
            view_id: crate::desktop::ViewId::for_test(1),
            output_name: "nested".to_owned(),
            barrier: Some(latest.clone()),
            source_rank: 0,
            special: false,
            effects: Vec::new(),
            fade: WindowMinimizeFade::new(
                TransitionGeneration::FIRST,
                LayoutRect::new((10, 20), (100, 80)),
                spec(),
            ),
        });

        old.signal();
        assert!(
            shell
                .handoff_ready_minimize_transaction(&old, &[], true)
                .is_empty()
        );
        assert_eq!(shell.minimize_presentations.len(), 1);
        assert!(!shell.minimize_presentations[0].fade.prepare(Duration::ZERO));

        latest.signal();
        assert!(
            shell
                .handoff_ready_minimize_transaction(&latest, &[], true)
                .is_empty()
        );
        assert_eq!(shell.minimize_presentations.len(), 1);
        assert!(shell.minimize_presentations[0].fade.prepare(Duration::ZERO));
    }

    #[test]
    fn only_waiting_minimize_on_the_exact_barrier_covers_a_topology_removal() {
        let current = Barrier::new(false);
        let other = Barrier::new(false);
        let view_id = crate::desktop::ViewId::for_test(1);
        let mut shell = ShellState::default();
        shell.minimize_presentations.push(MinimizePresentation {
            view_id,
            output_name: "nested".to_owned(),
            barrier: Some(current.clone()),
            source_rank: 0,
            special: false,
            effects: Vec::new(),
            fade: WindowMinimizeFade::new(
                TransitionGeneration::FIRST,
                LayoutRect::new((10, 20), (100, 80)),
                spec(),
            ),
        });

        assert_eq!(shell.detached_minimize_removals(&current), vec![view_id]);
        assert!(shell.detached_minimize_removals(&other).is_empty());

        shell.minimize_presentations[0].fade.hold_for_restore();
        assert!(shell.detached_minimize_removals(&current).is_empty());
    }

    #[test]
    fn unresolved_topology_uses_the_immediate_coherent_fallback() {
        assert!(admit_minimize_animation(false, true));
        assert!(!admit_minimize_animation(true, true));
        assert!(!admit_minimize_animation(false, false));
        assert!(!admit_minimize_animation(true, false));
    }
}
