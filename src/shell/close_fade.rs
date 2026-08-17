use std::time::Duration;

use smithay::backend::renderer::{element::Id, utils::CommitCounter};

use crate::{
    animation::{AnimationFrameSample, Timeline, TransitionGeneration},
    desktop::ViewId,
    layout::LayoutRect,
};

use super::{ClosingPresentation, ShellState, hit_test::SceneDamage};

const MAX_RUNNING_CLOSES_PER_OUTPUT: usize = 32;

#[derive(Clone, Copy, Debug)]
struct PendingCloseSample {
    frame: AnimationFrameSample,
    alpha: f32,
    scale: f64,
    offset: (i32, i32),
    endpoint: bool,
}

#[derive(Clone, Copy, Debug)]
enum ClosePhase {
    Waiting,
    Source,
    Running(Timeline),
}

pub(super) struct WindowCloseFade {
    generation: TransitionGeneration,
    outer: LayoutRect,
    accepted_alpha: f32,
    accepted_scale: f64,
    accepted_offset: (i32, i32),
    pending: Option<PendingCloseSample>,
    phase: ClosePhase,
    spec: Option<sweets_config::WindowAnimationSpec>,
    damage_id: Id,
    damage_commit: CommitCounter,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CloseFadeSceneSample {
    pub(super) generation: TransitionGeneration,
    pub(super) outer: LayoutRect,
    pub(super) geometry_outer: LayoutRect,
    pub(super) alpha: f32,
    pub(super) scale: f64,
    pub(super) offset: (i32, i32),
    pub(super) effect: sweets_config::WindowAnimationType,
}

impl WindowCloseFade {
    pub(super) fn generation(&self) -> TransitionGeneration {
        self.generation
    }

    pub(super) fn new(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: Option<sweets_config::WindowAnimationSpec>,
    ) -> Self {
        Self {
            generation,
            outer,
            accepted_alpha: 1.0,
            accepted_scale: 1.0,
            accepted_offset: (0, 0),
            pending: None,
            phase: ClosePhase::Waiting,
            spec,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
        }
    }

    fn begin(&mut self) -> bool {
        let Some(spec) = self
            .spec
            .filter(|spec| spec.enabled() && !spec.duration().is_zero())
        else {
            return false;
        };
        self.spec = Some(spec);
        self.phase = ClosePhase::Source;
        true
    }

    fn prepare(&mut self, sampled_at: Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (progress, endpoint) = match self.phase {
            ClosePhase::Waiting => return false,
            ClosePhase::Source => (0.0, false),
            ClosePhase::Running(timeline) => (
                timeline.bounded_progress(sampled_at),
                timeline.is_done(sampled_at),
            ),
        };
        let alpha = (1.0 - progress) as f32;
        self.damage_commit.increment();
        self.pending = Some(PendingCloseSample {
            frame: AnimationFrameSample::new(self.generation, sampled_at),
            alpha: alpha.clamp(0.0, 1.0),
            scale: closing_scale(self.spec, progress),
            offset: closing_offset(self.spec, progress),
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
        self.accepted_alpha = pending.alpha;
        self.accepted_scale = pending.scale;
        self.accepted_offset = pending.offset;
        match self.phase {
            ClosePhase::Source => {
                let timeline = self.spec.and_then(|spec| {
                    Timeline::from_config(
                        true,
                        0.0,
                        1.0,
                        pending.frame.sampled_at(),
                        spec.animation(),
                    )
                    .ok()
                    .flatten()
                });
                if let Some(timeline) = timeline {
                    self.phase = ClosePhase::Running(timeline);
                    false
                } else {
                    self.accepted_alpha = 0.0;
                    self.accepted_scale = closing_scale(self.spec, 1.0);
                    self.accepted_offset = closing_endpoint_offset(self.spec);
                    true
                }
            }
            ClosePhase::Running(_) if pending.endpoint => {
                self.accepted_alpha = 0.0;
                self.accepted_scale = closing_scale(self.spec, 1.0);
                self.accepted_offset = closing_endpoint_offset(self.spec);
                true
            }
            ClosePhase::Running(_) => false,
            ClosePhase::Waiting => false,
        }
    }

    fn scene_sample(&self) -> CloseFadeSceneSample {
        let (alpha, scale, offset) = self.pending.map_or(
            (
                self.accepted_alpha,
                self.accepted_scale,
                self.accepted_offset,
            ),
            |pending| (pending.alpha, pending.scale, pending.offset),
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
            effect: self
                .spec
                .map_or(sweets_config::WindowAnimationType::Fade, |spec| {
                    spec.effect()
                }),
        }
    }

    fn damage(&self, output_name: &str, special: bool) -> Option<SceneDamage> {
        self.pending?;
        Some(SceneDamage {
            id: self.damage_id.clone(),
            commit: self.damage_commit,
            geometry: super::open_fade::transition_damage_bounds(
                self.outer,
                closing_endpoint_offset(self.spec),
                crate::rendering::MAX_EXPANDED_RADIUS,
            ),
            output_name: output_name.to_owned(),
            exclusive_output: true,
            special,
        })
    }

    fn is_waiting(&self) -> bool {
        matches!(self.phase, ClosePhase::Waiting)
    }

    fn disable(&mut self) {
        self.spec = None;
    }
}

fn closing_scale(spec: Option<sweets_config::WindowAnimationSpec>, progress: f64) -> f64 {
    spec.map_or(1.0, |spec| {
        super::open_fade::whole_object_scale(spec, 1.0 - progress.clamp(0.0, 1.0))
    })
}

fn closing_offset(spec: Option<sweets_config::WindowAnimationSpec>, progress: f64) -> (i32, i32) {
    spec.map_or((0, 0), |spec| {
        super::open_fade::whole_object_offset(spec, 1.0 - progress.clamp(0.0, 1.0))
    })
}

fn closing_endpoint_offset(spec: Option<sweets_config::WindowAnimationSpec>) -> (i32, i32) {
    spec.map(super::open_fade::whole_object_endpoint_offset)
        .unwrap_or((0, 0))
}

impl ClosingPresentation {
    pub(super) fn barrier_is(&self, barrier: &smithay::wayland::compositor::Barrier) -> bool {
        self.barrier.as_ref() == Some(barrier)
    }

    pub(super) fn holds_visual_focus(&self) -> bool {
        self.held_focus && self.fade.is_waiting()
    }

    pub(super) fn scene_sample(&self) -> CloseFadeSceneSample {
        self.fade.scene_sample()
    }
}

impl super::VacatedSlotPresentation {
    pub(super) fn scene_sample(&self) -> CloseFadeSceneSample {
        self.fade.scene_sample()
    }
}

impl ShellState {
    pub(super) fn rebind_close_presentations(
        &mut self,
        from: &smithay::wayland::compositor::Barrier,
        to: &smithay::wayland::compositor::Barrier,
    ) -> bool {
        let mut changed = false;
        for closing in &mut self.closing_presentations {
            changed |= super::transaction::rebind_barrier(&mut closing.barrier, from, to);
        }
        for presentation in &mut self.vacated_slot_presentations {
            if presentation.barrier == *from {
                presentation.barrier = to.clone();
                changed = true;
            }
        }
        changed
    }

    pub(super) fn handoff_close_presentations(
        &mut self,
        barrier: &smithay::wayland::compositor::Barrier,
    ) -> bool {
        let before = self.vacated_slot_presentations.len();
        self.vacated_slot_presentations
            .retain(|presentation| presentation.barrier != *barrier);
        let mut changed = before != self.vacated_slot_presentations.len();
        let mut running = self
            .closing_presentations
            .iter()
            .filter(|closing| !closing.fade.is_waiting())
            .fold(
                std::collections::HashMap::<String, usize>::new(),
                |mut counts, closing| {
                    *counts.entry(closing.output_name.clone()).or_default() += 1;
                    counts
                },
            );
        self.closing_presentations.retain_mut(|closing| {
            if !closing.barrier_is(barrier) {
                return true;
            }
            closing.barrier = None;
            changed = true;
            let count = running.entry(closing.output_name.clone()).or_default();
            if *count >= MAX_RUNNING_CLOSES_PER_OUTPUT || !closing.fade.begin() {
                return false;
            }
            *count += 1;
            true
        });
        changed
    }

    pub(crate) fn prepare_window_close_frame(
        &mut self,
        output_name: &str,
        sampled_at: Duration,
    ) -> bool {
        let mut prepared = false;
        for closing in &mut self.closing_presentations {
            if closing.output_name == output_name {
                prepared |= closing.fade.prepare(sampled_at);
            }
        }
        for minimizing in &mut self.minimize_presentations {
            if minimizing.output_name == output_name {
                prepared |= minimizing.fade.prepare(sampled_at);
            }
        }
        prepared
    }

    pub(crate) fn accept_window_close_frame(&mut self, output_name: &str) -> bool {
        let accepted = self
            .closing_presentations
            .iter()
            .any(|closing| closing.output_name == output_name && closing.fade.pending.is_some());
        let accepted = accepted
            || self.minimize_presentations.iter().any(|minimizing| {
                minimizing.output_name == output_name && minimizing.fade.has_pending()
            });
        self.closing_presentations
            .retain_mut(|closing| closing.output_name != output_name || !closing.fade.accept());
        self.minimize_presentations.retain_mut(|minimizing| {
            minimizing.output_name != output_name || !minimizing.fade.accept()
        });
        accepted
    }

    pub(crate) fn window_close_paces_output(&self, output_name: &str) -> bool {
        self.closing_presentations
            .iter()
            .any(|closing| closing.output_name == output_name && !closing.fade.is_waiting())
            || self.minimize_presentations.iter().any(|minimizing| {
                minimizing.output_name == output_name && !minimizing.fade.is_waiting()
            })
    }

    pub(crate) fn settle_window_close_fades(&mut self) -> bool {
        let changed = !self.closing_presentations.is_empty()
            || !self.minimize_presentations.is_empty()
            || !self.vacated_slot_presentations.is_empty();
        self.closing_presentations.clear();
        self.minimize_presentations.clear();
        self.vacated_slot_presentations.clear();
        changed
    }

    pub(super) fn has_vacated_slot_presentation(&self, view_id: ViewId) -> bool {
        self.vacated_slot_presentations
            .iter()
            .any(|presentation| presentation.view_id == view_id)
    }

    pub(super) fn disable_window_close_fades(&mut self) -> bool {
        let before = self.closing_presentations.len();
        self.closing_presentations.retain_mut(|closing| {
            if closing.fade.is_waiting() {
                closing.fade.disable();
                true
            } else {
                false
            }
        });
        before != self.closing_presentations.len()
    }

    pub(super) fn close_fade_damage(&self, view_id: ViewId) -> Option<SceneDamage> {
        let closing = self
            .closing_presentations
            .iter()
            .find(|closing| closing.view_id == view_id)?;
        closing.fade.damage(&closing.output_name, closing.special)
    }
}

#[cfg(test)]
mod tests {
    use super::WindowCloseFade;
    use crate::{animation::TransitionGeneration, layout::LayoutRect};
    use smithay::wayland::compositor::Barrier;
    use std::time::Duration;

    fn spec() -> sweets_config::WindowAnimationSpec {
        sweets_config::load_source(
            std::path::Path::new("/test/close.lua"),
            b"sweets.animations({ window_close = { duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
        .expect("valid animation config")
        .animations()
        .window_close()
    }

    fn zoom_spec() -> sweets_config::WindowAnimationSpec {
        sweets_config::load_source(
            std::path::Path::new("/test/close-zoom.lua"),
            b"sweets.animations({ window_close = { type = 'zoom', scale = 0.8, duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
        .expect("valid close zoom config")
        .animations()
        .window_close()
    }

    fn slide_spec() -> sweets_config::WindowAnimationSpec {
        sweets_config::load_source(
            std::path::Path::new("/test/close-slide.lua"),
            b"sweets.animations({ window_close = { type = 'slide', direction = 'up', distance = 48, duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
        .expect("valid close slide config")
        .animations()
        .window_close()
    }

    #[test]
    fn close_waits_for_handoff_then_fades_from_exact_source_to_zero() {
        let mut close = WindowCloseFade::new(
            TransitionGeneration::FIRST,
            LayoutRect::new((10, 20), (100, 80)),
            Some(spec()),
        );
        assert!(!close.prepare(Duration::ZERO));
        assert!(close.begin());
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
    fn vacated_slot_cover_follows_the_latest_reflow_barrier() {
        let mut shell = crate::shell::ShellState::default();
        let view_id = crate::desktop::ViewId::for_test(7);
        let source = LayoutRect::new((10, 20), (100, 80));
        let first = Barrier::new(false);
        let latest = Barrier::new(false);
        shell
            .vacated_slot_presentations
            .push(crate::shell::VacatedSlotPresentation {
                view_id,
                output_name: "test".to_owned(),
                barrier: first.clone(),
                special: false,
                effects: Vec::new(),
                fade: WindowCloseFade::new(TransitionGeneration::FIRST, source, None),
            });

        assert!(shell.has_vacated_slot_presentation(view_id));
        assert!(shell.rebind_close_presentations(&first, &latest));
        assert!(!shell.handoff_close_presentations(&first));
        assert!(shell.has_vacated_slot_presentation(view_id));
        assert!(shell.handoff_close_presentations(&latest));
        assert!(!shell.has_vacated_slot_presentation(view_id));
    }

    #[test]
    fn closing_zoom_uses_one_uniform_source_midpoint_and_endpoint() {
        let mut close = WindowCloseFade::new(
            TransitionGeneration::FIRST,
            LayoutRect::new((10, 20), (100, 80)),
            Some(zoom_spec()),
        );
        assert!(close.begin());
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
    fn closing_slide_translates_rigidly_to_its_hidden_endpoint() {
        let mut close = WindowCloseFade::new(
            TransitionGeneration::FIRST,
            LayoutRect::new((10, 20), (100, 80)),
            Some(slide_spec()),
        );
        assert!(close.begin());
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
}
