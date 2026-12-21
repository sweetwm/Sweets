//! shared mechanics for outgoing window images.

use std::time::Duration;

use smithay::wayland::compositor::Barrier;

use crate::desktop::ViewId;

use super::visibility::{VisibilityDirection, VisibilitySceneSample};

use crate::shell::{OutgoingKind, OutgoingPresentation, ShellState, hit_test::SceneDamage};

const MAX_RUNNING_CLOSES_PER_OUTPUT: usize = 32;

impl OutgoingPresentation {
    #[expect(
        clippy::too_many_arguments,
        reason = "one image needs its identity, its policy, its barrier and its captured visuals"
    )]
    pub(in crate::shell) fn new(
        view_id: ViewId,
        output_name: String,
        kind: OutgoingKind,
        barrier: Option<Barrier>,
        source_rank: usize,
        special: bool,
        captured: crate::shell::transaction::CapturedVisuals,
        fade: super::visibility::WindowVisibilityFade,
        block_out: sweets_config::BlockOut,
        block_out_id: smithay::backend::renderer::element::Id,
    ) -> Self {
        Self {
            overview_tile: captured.overview_tile,
            view_id,
            output_name,
            kind,
            barrier,
            source_rank,
            special,
            effects: captured.effects,
            tabs: captured.tabs,
            shadow: captured.shadow,
            dim_around: captured.dim_around,
            fade,
            block_out,
            block_out_id,
        }
    }

    /// the block-out this image was captured under
    pub(in crate::shell) const fn block_out(&self) -> sweets_config::BlockOut {
        self.block_out
    }

    /// the rectangle that replaces this image in a blocked capture, at the
    /// rectangle the image is currently composited into
    pub(in crate::shell) fn block_out_element(&self) -> crate::shell::SceneBorder {
        let outer = self.scene_sample().geometry_outer;
        crate::shell::appearance::visual::block_out_fill(
            self.block_out_id.clone(),
            smithay::backend::renderer::utils::CommitCounter::default(),
            smithay::utils::Rectangle::new(outer.location.into(), outer.size.into()),
            &self.output_name,
            false,
            self.special,
        )
    }

    pub(in crate::shell) const fn view_id(&self) -> ViewId {
        self.view_id
    }

    pub(in crate::shell) fn output_name(&self) -> &str {
        &self.output_name
    }

    pub(in crate::shell) const fn kind(&self) -> OutgoingKind {
        self.kind
    }

    pub(in crate::shell) const fn source_rank(&self) -> usize {
        self.source_rank
    }

    pub(in crate::shell) const fn special(&self) -> bool {
        self.special
    }

    pub(in crate::shell) fn effects(&self) -> &[crate::shell::SceneBlur] {
        &self.effects
    }

    pub(in crate::shell) fn barrier_is(&self, barrier: &Barrier) -> bool {
        self.barrier.as_ref() == Some(barrier)
    }

    pub(in crate::shell) fn holds_visual_focus(&self) -> bool {
        matches!(self.kind, OutgoingKind::Closing { held_focus: true }) && self.fade.is_waiting()
    }

    pub(in crate::shell) fn scene_sample(&self) -> VisibilitySceneSample {
        self.fade.scene_sample()
    }

    pub(in crate::shell) fn damage(&self) -> Option<SceneDamage> {
        self.fade.damage(&self.output_name, self.special)
    }

    pub(in crate::shell) const fn generation(&self) -> crate::animation::TransitionGeneration {
        self.fade.generation()
    }

    pub(in crate::shell) const fn outer(&self) -> crate::layout::LayoutRect {
        self.fade.outer()
    }

    pub(in crate::shell) const fn is_waiting(&self) -> bool {
        self.fade.is_waiting()
    }

    pub(in crate::shell) fn is_waiting_for(&self, direction: VisibilityDirection) -> bool {
        self.fade.is_waiting_for(direction)
    }

    pub(in crate::shell) fn hold_for(&mut self, direction: VisibilityDirection) {
        self.fade.hold_for(direction);
    }

    pub(in crate::shell) fn begin(&mut self, direction: VisibilityDirection) -> bool {
        self.fade.begin(direction)
    }

    /// binds this image to the barrier that will release it, or to none while
    /// its policy holds it directly.
    pub(in crate::shell) fn rebind(&mut self, barrier: Option<Barrier>) {
        self.barrier = barrier;
    }

    #[cfg(test)]
    pub(in crate::shell) fn prepare(&mut self, sampled_at: Duration) -> bool {
        self.fade.prepare(sampled_at)
    }

    pub(in crate::shell) fn unbind(&mut self) {
        self.barrier = None;
    }
}

impl ShellState {
    pub(in crate::shell) fn outgoing(&self) -> impl Iterator<Item = &OutgoingPresentation> {
        self.presentation.outgoing.iter()
    }

    pub(in crate::shell) fn outgoing_of(
        &self,
        kind: fn(OutgoingKind) -> bool,
    ) -> impl Iterator<Item = &OutgoingPresentation> {
        self.presentation
            .outgoing
            .iter()
            .filter(move |presentation| kind(presentation.kind))
    }

    pub(in crate::shell) fn outgoing_of_mut(
        &mut self,
        kind: fn(OutgoingKind) -> bool,
    ) -> impl Iterator<Item = &mut OutgoingPresentation> {
        self.presentation
            .outgoing
            .iter_mut()
            .filter(move |presentation| kind(presentation.kind))
    }

    /// moves every outgoing image waiting on one barrier onto its replacement,
    /// so a superseded round cannot retire an image the newest round still
    /// needs.
    pub(in crate::shell) fn rebind_outgoing_presentations(
        &mut self,
        from: &Barrier,
        to: &Barrier,
    ) -> bool {
        let mut changed = false;
        for presentation in &mut self.presentation.outgoing {
            changed |=
                crate::shell::transaction::rebind_barrier(&mut presentation.barrier, from, to);
        }
        for view in &mut self.views {
            changed |= crate::shell::transaction::rebind_barrier(
                &mut view.pending_restore_barrier,
                from,
                to,
            );
        }
        changed
    }

    /// releases the closing images and vacated covers bound to one barrier.
    ///
    /// a vacated cover has nowhere to travel, so it retires outright; a closing
    /// image starts its outward travel, bounded per output so a burst of closes
    /// cannot accumulate renderer images without limit.
    pub(in crate::shell) fn handoff_close_presentations(&mut self, barrier: &Barrier) -> bool {
        let overview = self.overview_open() || self.overview_presented();
        let settled_overview = self.overview_is_settled() && self.overview_drag.is_none();
        let mut changed = false;
        let mut running = self
            .presentation
            .outgoing
            .iter()
            .filter(|presentation| {
                presentation.kind.is_closing() && !presentation.fade.is_waiting()
            })
            .fold(
                std::collections::HashMap::<String, usize>::new(),
                |mut counts, presentation| {
                    *counts.entry(presentation.output_name.clone()).or_default() += 1;
                    counts
                },
            );
        self.presentation.outgoing.retain_mut(|presentation| {
            if !presentation.kind.is_closing() && !presentation.kind.is_vacated_slot() {
                return true;
            }
            if !presentation.barrier_is(barrier) {
                return true;
            }
            changed = true;
            if presentation.kind.is_vacated_slot() {
                return false;
            }
            if let Some(tile) = &presentation.overview_tile {
                if !settled_overview {
                    tracing::debug!(output = %tile.output_name, view = ?presentation.view_id, "window closing animation refused at Overview handoff");
                    return false;
                }
            } else if overview {
                tracing::debug!(view = ?presentation.view_id, "window closing animation refused: the source has no Overview tile");
                return false;
            }
            presentation.barrier = None;
            let count = running.entry(presentation.output_name.clone()).or_default();
            if *count >= MAX_RUNNING_CLOSES_PER_OUTPUT {
                // admission already logged "started a window closing" for this view
                tracing::debug!(
                    view = ?presentation.view_id,
                    output = %presentation.output_name,
                    running = *count,
                    "window closing dropped at handoff because its output already runs the most closes"
                );
                return false;
            }
            if !presentation.fade.begin(VisibilityDirection::Out) {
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
        for presentation in &mut self.presentation.outgoing {
            if presentation.output_name == output_name {
                prepared |= presentation.fade.prepare(sampled_at);
            }
        }
        prepared
    }

    pub(crate) fn accept_window_close_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.presentation.outgoing.iter().any(|presentation| {
            presentation.output_name == output_name && presentation.fade.has_pending()
        });
        self.presentation.outgoing.retain_mut(|presentation| {
            presentation.output_name != output_name || !presentation.fade.accept()
        });
        accepted
    }

    pub(crate) fn window_close_paces_output(&self, output_name: &str) -> bool {
        self.presentation.outgoing.iter().any(|presentation| {
            presentation.output_name == output_name && !presentation.fade.is_waiting()
        })
    }

    pub(crate) fn settle_window_close_fades(&mut self) -> bool {
        let changed = !self.presentation.outgoing.is_empty();
        self.presentation.outgoing.clear();
        changed
    }

    pub(in crate::shell) fn has_vacated_slot_presentation(&self, view_id: ViewId) -> bool {
        self.presentation.outgoing.iter().any(|presentation| {
            presentation.kind.is_vacated_slot() && presentation.view_id == view_id
        })
    }

    /// drops every closing image that has not been released yet, and lets the
    /// ones already travelling finish.
    pub(in crate::shell) fn disable_window_close_fades(&mut self) -> bool {
        let before = self.presentation.outgoing.len();
        self.presentation.outgoing.retain_mut(|presentation| {
            if !presentation.kind.is_closing() {
                return true;
            }
            if presentation.fade.is_waiting() {
                presentation.fade.disable();
                true
            } else {
                false
            }
        });
        before != self.presentation.outgoing.len()
    }

    /// the scene elements for one outgoing image: its held pixels, the effects captured with it,
    /// and its damage.
    pub(in crate::shell) fn outgoing_scene_elements(
        &self,
        presentation: &OutgoingPresentation,
        fatal: bool,
    ) -> Vec<crate::shell::hit_test::SceneElement> {
        let sample = presentation.scene_sample();
        let effects = presentation
            .effects()
            .iter()
            .cloned()
            .map(|mut effect| {
                effect.alpha *= sample.alpha;
                crate::shell::hit_test::project_window_blur(
                    &mut effect,
                    sample.outer,
                    sample.scale,
                    sample.offset,
                );
                effect
            })
            .collect();
        let mut elements = vec![crate::shell::hit_test::SceneElement::CloseFade(Box::new(
            crate::shell::hit_test::SceneCloseFade {
                image: presentation.view_id().into(),
                generation: sample.generation,
                output_name: presentation.output_name().to_owned(),
                outer: sample.outer,
                geometry_outer: sample.geometry_outer,
                alpha: sample.alpha,
                effect: sample.effect,
                effects,
                // a window's shadow is already in the image; only how far it
                // reaches is still the scene's business
                shadow: None,
                shadow_bounds: presentation.shadow.clone().map(|mut shadow| {
                    crate::shell::hit_test::project_window_shadow(
                        &mut shadow,
                        sample.outer,
                        sample.scale,
                        sample.offset,
                    );
                    shadow.geometry
                }),
                special: presentation.special(),
                failure_is_fatal: fatal,
            },
        ))];
        elements.splice(0..0, self.outgoing_tab_elements(presentation));
        // directly below the image, fading with the transition's progress
        // rather than with the alpha the image is drawn at
        if let Some(request) = &presentation.dim_around {
            elements.extend(request.at(sample.visibility));
        }
        if fatal && let Some(damage) = presentation.damage() {
            elements.push(crate::shell::hit_test::SceneElement::Damage(damage));
        }
        elements
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        animation::TransitionGeneration,
        layout::LayoutRect,
        shell::{OutgoingKind, OutgoingPresentation, transition::visibility::WindowVisibilityFade},
    };
    use smithay::wayland::compositor::Barrier;

    fn cover(kind: OutgoingKind, barrier: &Barrier) -> OutgoingPresentation {
        OutgoingPresentation {
            overview_tile: None,
            view_id: crate::desktop::ViewId::for_test(7),
            output_name: "test".to_owned(),
            kind,
            barrier: Some(barrier.clone()),
            source_rank: 0,
            special: false,
            effects: Vec::new(),
            tabs: Vec::new(),
            shadow: None,
            dim_around: None,
            block_out: sweets_config::BlockOut::default(),
            block_out_id: smithay::backend::renderer::element::Id::new(),
            fade: WindowVisibilityFade::new(
                TransitionGeneration::FIRST,
                LayoutRect::new((10, 20), (100, 80)),
                None,
            ),
        }
    }

    /// a superseded round must hand its cover to the newest barrier, or the
    /// vacated slot is exposed while the replacement is still unready.
    #[test]
    fn vacated_slot_cover_follows_the_latest_reflow_barrier() {
        let mut shell = crate::shell::ShellState::default();
        let view_id = crate::desktop::ViewId::for_test(7);
        let first = Barrier::new(false);
        let latest = Barrier::new(false);
        shell
            .presentation
            .outgoing
            .push(cover(OutgoingKind::VacatedSlot, &first));

        assert!(shell.has_vacated_slot_presentation(view_id));
        assert!(shell.rebind_outgoing_presentations(&first, &latest));
        assert!(!shell.handoff_close_presentations(&first));
        assert!(shell.has_vacated_slot_presentation(view_id));
        assert!(shell.handoff_close_presentations(&latest));
        assert!(!shell.has_vacated_slot_presentation(view_id));
    }

    /// one barrier releases every kind waiting on it, and each kind retires the
    /// way its policy requires: a cover outright, a close into its travel.
    #[test]
    fn one_barrier_releases_each_kind_its_own_way() {
        let mut shell = crate::shell::ShellState::default();
        let barrier = Barrier::new(false);
        shell
            .presentation
            .outgoing
            .push(cover(OutgoingKind::VacatedSlot, &barrier));
        shell
            .presentation
            .outgoing
            .push(cover(OutgoingKind::Closing { held_focus: false }, &barrier));
        shell
            .presentation
            .outgoing
            .push(cover(OutgoingKind::Minimizing, &barrier));

        assert!(shell.handoff_close_presentations(&barrier));
        // the cover is gone, the close could not animate without a spec, and
        // the minimizing image is untouched because minimize owns its handoff.
        assert_eq!(shell.presentation.outgoing.len(), 1);
        assert!(shell.presentation.outgoing[0].kind.is_minimizing());
    }
}
