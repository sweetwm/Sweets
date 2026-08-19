//! Ownership policy for minimize and restore images.
//!
//! Minimize holds the last presented pixels of a window that is leaving the
//! desktop, and restore reverses the same held image back into it. Both use the
//! shared transition in [`super::visibility_fade`]; this module owns admission,
//! barrier binding, and the reversal rules that make a rapid toggle continue
//! from the sample the user last saw.

use smithay::wayland::compositor::Barrier;

use crate::desktop::ViewId;

use super::{
    MinimizePresentation, ShellState,
    hit_test::SceneDamage,
    visibility_fade::{VisibilityDirection, VisibilitySceneSample, WindowVisibilityFade},
};

const MAX_RUNNING_MINIMIZES_PER_OUTPUT: usize = 32;

fn admit_minimize_animation(transaction_active: bool, destination_materialized: bool) -> bool {
    !transaction_active && destination_materialized
}

impl MinimizePresentation {
    pub(super) fn scene_sample(&self) -> VisibilitySceneSample {
        self.fade.scene_sample()
    }

    fn barrier_is(&self, barrier: &Barrier) -> bool {
        self.barrier.as_ref() == Some(barrier)
    }

    fn covers_removal_at(&self, barrier: &Barrier) -> bool {
        self.barrier_is(barrier) && self.fade.is_waiting_for(VisibilityDirection::Out)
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
            presentation.fade.hold_for(VisibilityDirection::Out);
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
            fade: WindowVisibilityFade::new(generation, opening.outer, Some(spec)),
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
        presentation.fade.hold_for(VisibilityDirection::Out);
        presentation.fade.begin(VisibilityDirection::Out)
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
                let id = view.id();
                Some((
                    id,
                    self.presented_view_target(id)?.0,
                    self.presented_output_name(id)?.to_owned(),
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
            if presentation.fade.is_waiting_for(VisibilityDirection::Out) {
                let count = running.entry(presentation.output_name.clone()).or_default();
                if *count >= MAX_RUNNING_MINIMIZES_PER_OUTPUT
                    || !presentation.fade.begin(VisibilityDirection::Out)
                {
                    return false;
                }
                *count += 1;
                return true;
            }
            if presentation.fade.is_waiting_for(VisibilityDirection::In)
                && added.contains(&presentation.view_id)
            {
                let compatible = targets
                    .iter()
                    .find(|(id, _, _)| *id == presentation.view_id)
                    .is_some_and(|(_, outer, output)| {
                        *outer == presentation.fade.outer() && *output == presentation.output_name
                    });
                if compatible && presentation.fade.begin(VisibilityDirection::In) {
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
        presentation.fade.hold_for(VisibilityDirection::In);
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

    use super::{
        MinimizePresentation, ShellState, VisibilityDirection, WindowVisibilityFade,
        admit_minimize_animation,
    };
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

    fn presentation(barrier: Option<Barrier>, view: u64) -> MinimizePresentation {
        MinimizePresentation {
            view_id: crate::desktop::ViewId::for_test(view),
            output_name: "nested".to_owned(),
            barrier,
            source_rank: 0,
            special: false,
            effects: Vec::new(),
            fade: WindowVisibilityFade::new(
                TransitionGeneration::FIRST,
                LayoutRect::new((10, 20), (100, 80)),
                Some(spec()),
            ),
        }
    }

    #[test]
    fn rapid_retarget_ignores_an_older_transaction_handoff() {
        let old = Barrier::new(false);
        let latest = Barrier::new(false);
        let mut shell = ShellState::default();
        shell
            .minimize_presentations
            .push(presentation(Some(latest.clone()), 1));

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
        let mut shell = ShellState::default();
        shell
            .minimize_presentations
            .push(presentation(Some(current.clone()), 1));
        let view_id = shell.minimize_presentations[0].view_id;

        assert_eq!(shell.detached_minimize_removals(&current), vec![view_id]);
        assert!(shell.detached_minimize_removals(&other).is_empty());

        shell.minimize_presentations[0]
            .fade
            .hold_for(VisibilityDirection::In);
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
