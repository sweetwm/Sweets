//! Ownership policy for outgoing window images.
//!
//! A closing window and a vacated tile cover both hold the last presented
//! pixels until the reflow barrier that replaces them is ready. The transition
//! itself lives in [`super::visibility_fade`]; this module decides when one is
//! created, which barrier owns it, and when it retires.

use std::time::Duration;

use crate::desktop::ViewId;

use super::{
    ClosingPresentation, ShellState,
    hit_test::SceneDamage,
    visibility_fade::{VisibilityDirection, VisibilitySceneSample},
};

const MAX_RUNNING_CLOSES_PER_OUTPUT: usize = 32;

impl ClosingPresentation {
    pub(super) fn barrier_is(&self, barrier: &smithay::wayland::compositor::Barrier) -> bool {
        self.barrier.as_ref() == Some(barrier)
    }

    pub(super) fn holds_visual_focus(&self) -> bool {
        self.held_focus && self.fade.is_waiting()
    }

    pub(super) fn scene_sample(&self) -> VisibilitySceneSample {
        self.fade.scene_sample()
    }
}

impl super::VacatedSlotPresentation {
    pub(super) fn scene_sample(&self) -> VisibilitySceneSample {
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
            if *count >= MAX_RUNNING_CLOSES_PER_OUTPUT
                || !closing.fade.begin(VisibilityDirection::Out)
            {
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
            .any(|closing| closing.output_name == output_name && closing.fade.has_pending());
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
    use crate::{
        animation::TransitionGeneration, layout::LayoutRect,
        shell::visibility_fade::WindowVisibilityFade,
    };
    use smithay::wayland::compositor::Barrier;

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
                fade: WindowVisibilityFade::new(TransitionGeneration::FIRST, source, None),
            });

        assert!(shell.has_vacated_slot_presentation(view_id));
        assert!(shell.rebind_close_presentations(&first, &latest));
        assert!(!shell.handoff_close_presentations(&first));
        assert!(shell.has_vacated_slot_presentation(view_id));
        assert!(shell.handoff_close_presentations(&latest));
        assert!(!shell.has_vacated_slot_presentation(view_id));
    }
}
