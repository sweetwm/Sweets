//! ownership policy for minimize and restore images.

use smithay::wayland::compositor::Barrier;

use crate::desktop::ViewId;

use super::visibility::{VisibilityDirection, WindowVisibilityFade};

use crate::shell::{OutgoingKind, OutgoingPresentation, ShellState};

const MAX_RUNNING_MINIMIZES_PER_OUTPUT: usize = 32;

fn admit_minimize_animation(transaction_active: bool, destination_materialized: bool) -> bool {
    !transaction_active && destination_materialized
}

impl OutgoingPresentation {
    fn covers_removal_at(&self, barrier: &Barrier) -> bool {
        self.barrier_is(barrier) && self.is_waiting_for(VisibilityDirection::Out)
    }
}

impl ShellState {
    pub(in crate::shell) fn detached_minimize_removals(&self, barrier: &Barrier) -> Vec<ViewId> {
        self.outgoing_of(OutgoingKind::is_minimizing)
            .filter(|presentation| presentation.covers_removal_at(barrier))
            .map(OutgoingPresentation::view_id)
            .collect()
    }

    pub(in crate::shell) fn minimize_animation_is_admitted(&self, id: ViewId) -> bool {
        let transaction_active = self.presentation.is_active();
        let destination_materialized = self.resize_destination_is_materialized();
        let admitted = admit_minimize_animation(transaction_active, destination_materialized);
        if !admitted {
            tracing::debug!(
                ?id,
                transaction_active,
                destination_materialized,
                "window minimize or restore skipped because the presentation is not settled"
            );
        }
        admitted
    }

    pub(in crate::shell) fn settle_minimize_transition(&mut self, id: ViewId) -> bool {
        let before = self.presentation.outgoing.len();
        self.presentation.outgoing.retain(|presentation| {
            !presentation.kind().is_minimizing() || presentation.view_id() != id
        });
        let mut changed = before != self.presentation.outgoing.len();
        if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
            changed |= view.pending_restore_fade || view.pending_restore_barrier.is_some();
            view.pending_restore_fade = false;
            view.pending_restore_barrier = None;
            if view.open.as_ref().is_some_and(|open| open.is_restore()) {
                view.open = None;
                changed = true;
            }
        }
        changed
    }

    pub(in crate::shell) fn begin_minimize_presentation(&mut self, id: ViewId) -> bool {
        if !self.desktop.is_visible(id)
            || !self.presentation_order().any(|candidate| candidate == id)
        {
            tracing::debug!(
                ?id,
                "window minimize skipped because the window is not presented"
            );
            return false;
        }
        let global = self.animations.window_minimize();
        if !self.window_animations_enabled() || !global.enabled() {
            tracing::debug!(
                ?id,
                "window minimize skipped because its global animation family is disabled"
            );
            return false;
        }
        let Some((spec, from_rule)) =
            self.view_animation_spec(id, sweets_config::WindowAnimationFamily::Minimize, global)
        else {
            tracing::debug!(
                ?id,
                "window minimize skipped because a window rule turned its animations off"
            );
            return false;
        };
        let reversed = self
            .outgoing_of_mut(OutgoingKind::is_minimizing)
            .find(|presentation| presentation.view_id() == id)
            .map(|presentation| {
                presentation.hold_for(VisibilityDirection::Out);
                presentation.unbind();
            })
            .is_some();
        if reversed {
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.pending_restore_fade = false;
                view.pending_restore_barrier = None;
            }
            return true;
        }

        let opening = self.take_open_fade_for_close(id);
        self.capture_resize_presentation();
        let (Some(source_rank), Some(output_name)) = (
            self.presentation_order()
                .position(|candidate| candidate == id),
            self.presented_output_name(id).map(str::to_owned),
        ) else {
            tracing::debug!(
                ?id,
                "window minimize skipped because the held scene has no source for it"
            );
            return false;
        };
        let special = self.presented_is_special(id);
        let Some(captured) = self.capture_closing_visuals(id, &output_name, &opening) else {
            tracing::debug!(
                ?id,
                "window minimize skipped because its image was not captured"
            );
            return false;
        };
        let running = self
            .outgoing_of(OutgoingKind::is_minimizing)
            .filter(|presentation| presentation.output_name() == output_name)
            .count();
        if running >= MAX_RUNNING_MINIMIZES_PER_OUTPUT {
            tracing::debug!(
                ?id,
                output = output_name,
                running,
                "window minimize skipped because its output already runs the most minimizes"
            );
            return false;
        }
        let resolved = self.resolve_visibility(spec, opening.outer, &output_name, id);
        tracing::debug!(
            ?id,
            rule_style = from_rule,
            effect = spec.effect().name(),
            "started a window minimize"
        );
        let generation = self.next_generation();
        self.presentation.outgoing.push(OutgoingPresentation::new(
            id,
            output_name,
            OutgoingKind::Minimizing,
            None,
            source_rank,
            special,
            captured,
            WindowVisibilityFade::new(generation, opening.outer, Some(resolved))
                .with_transform_overshoot(),
            self.view_block_out(id),
            smithay::backend::renderer::element::Id::new(),
        ));
        true
    }

    pub(in crate::shell) fn mark_restore_fade(&mut self, id: ViewId) -> bool {
        let spec = self.animations.window_minimize();
        let eligible =
            self.window_animations_enabled() && spec.enabled() && self.desktop.is_mapped(id);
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

    /// destruction and unmap win over restore and let an owned outgoing image
    /// finish without retaining a waiting state.
    pub(in crate::shell) fn close_minimize_presentation(&mut self, id: ViewId) -> bool {
        let Some(presentation) = self
            .outgoing_of_mut(OutgoingKind::is_minimizing)
            .find(|presentation| presentation.view_id() == id)
        else {
            return false;
        };
        presentation.unbind();
        presentation.hold_for(VisibilityDirection::Out);
        presentation.begin(VisibilityDirection::Out)
    }

    pub(in crate::shell) fn settle_window_minimize_fades(&mut self) -> bool {
        let before = self.presentation.outgoing.len();
        self.presentation
            .outgoing
            .retain(|presentation| !presentation.kind().is_minimizing());
        let changed = before != self.presentation.outgoing.len();
        self.settle_window_restore_fades() || changed
    }

    pub(in crate::shell) fn bind_minimize_transaction(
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
            .outgoing_of_mut(OutgoingKind::is_minimizing)
            .find(|presentation| presentation.view_id() == id)
        {
            presentation.rebind(Some(barrier));
        }
    }

    /// releases only minimize/restore owners attached to the transaction that
    /// actually produced the now-ready topology. A newer rapid toggle replaces
    /// the owner's barrier, so an older coalesced completion cannot expose it.
    pub(in crate::shell) fn handoff_ready_minimize_transaction(
        &mut self,
        barrier: &Barrier,
        added: &[ViewId],
        covering_ready: bool,
    ) -> Vec<ViewId> {
        let mut handled_restores = Vec::new();
        let mut running = std::collections::HashMap::<String, usize>::new();
        for presentation in self.outgoing_of(OutgoingKind::is_minimizing) {
            if !presentation.barrier_is(barrier) && !presentation.is_waiting() {
                *running
                    .entry(presentation.output_name().to_owned())
                    .or_default() += 1;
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
        self.presentation.outgoing.retain_mut(|presentation| {
            if !presentation.kind().is_minimizing() || !presentation.barrier_is(barrier) {
                return true;
            }
            presentation.unbind();
            if !covering_ready {
                return false;
            }
            if presentation.is_waiting_for(VisibilityDirection::Out) {
                let count = running
                    .entry(presentation.output_name().to_owned())
                    .or_default();
                if *count >= MAX_RUNNING_MINIMIZES_PER_OUTPUT {
                    tracing::debug!(
                        id = ?presentation.view_id(),
                        output = presentation.output_name(),
                        running = *count,
                        "window minimize dropped at handoff because its output already runs the most minimizes"
                    );
                    return false;
                }
                if !presentation.begin(VisibilityDirection::Out) {
                    tracing::debug!(
                        id = ?presentation.view_id(),
                        "window minimize dropped at handoff because its animation no longer runs"
                    );
                    return false;
                }
                *count += 1;
                return true;
            }
            if presentation.is_waiting_for(VisibilityDirection::In)
                && added.contains(&presentation.view_id())
            {
                let compatible = targets
                    .iter()
                    .find(|(id, _, _)| *id == presentation.view_id())
                    .is_some_and(|(_, outer, output)| {
                        *outer == presentation.outer() && output == presentation.output_name()
                    });
                if compatible && presentation.begin(VisibilityDirection::In) {
                    handled_restores.push(presentation.view_id());
                    return true;
                }
            }
            false
        });
        handled_restores
    }

    pub(in crate::shell) fn hold_minimize_for_restore(&mut self, id: ViewId) -> bool {
        let Some(presentation) = self
            .outgoing_of_mut(OutgoingKind::is_minimizing)
            .find(|presentation| presentation.view_id() == id)
        else {
            return false;
        };
        presentation.hold_for(VisibilityDirection::In);
        true
    }
}

#[cfg(test)]
mod tests {
    use smithay::wayland::compositor::Barrier;

    use super::{
        OutgoingKind, OutgoingPresentation, ShellState, VisibilityDirection, WindowVisibilityFade,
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

    fn presentation(barrier: Option<Barrier>, view: u64) -> OutgoingPresentation {
        OutgoingPresentation::new(
            crate::desktop::ViewId::for_test(view),
            "nested".to_owned(),
            OutgoingKind::Minimizing,
            barrier,
            0,
            false,
            crate::shell::transaction::CapturedVisuals::default(),
            WindowVisibilityFade::new(
                TransitionGeneration::FIRST,
                LayoutRect::new((10, 20), (100, 80)),
                // a fade reads no distance, so the measurement is inert here
                Some(
                    crate::shell::transition::visibility::ResolvedVisibility::measured(
                        spec(),
                        LayoutRect::new((10, 20), (100, 80)),
                        LayoutRect::new((10, 20), (100, 80)),
                        LayoutRect::new((0, 0), (1920, 1080)),
                        LayoutRect::new((0, 0), (1920, 1080)),
                        crate::layout::SlideTie::Horizontal,
                    ),
                ),
            ),
            sweets_config::BlockOut::default(),
            smithay::backend::renderer::element::Id::new(),
        )
    }

    #[test]
    fn rapid_retarget_ignores_an_older_transaction_handoff() {
        let old = Barrier::new(false);
        let latest = Barrier::new(false);
        let mut shell = ShellState::default();
        shell
            .presentation
            .outgoing
            .push(presentation(Some(latest.clone()), 1));

        old.signal();
        assert!(
            shell
                .handoff_ready_minimize_transaction(&old, &[], true)
                .is_empty()
        );
        assert_eq!(shell.presentation.outgoing.len(), 1);
        assert!(!shell.presentation.outgoing[0].prepare(Duration::ZERO));

        latest.signal();
        assert!(
            shell
                .handoff_ready_minimize_transaction(&latest, &[], true)
                .is_empty()
        );
        assert_eq!(shell.presentation.outgoing.len(), 1);
        assert!(shell.presentation.outgoing[0].prepare(Duration::ZERO));
    }

    #[test]
    fn only_waiting_minimize_on_the_exact_barrier_covers_a_topology_removal() {
        let current = Barrier::new(false);
        let other = Barrier::new(false);
        let mut shell = ShellState::default();
        shell
            .presentation
            .outgoing
            .push(presentation(Some(current.clone()), 1));
        let view_id = shell.presentation.outgoing[0].view_id();

        assert_eq!(shell.detached_minimize_removals(&current), vec![view_id]);
        assert!(shell.detached_minimize_removals(&other).is_empty());

        shell.presentation.outgoing[0].hold_for(VisibilityDirection::In);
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
