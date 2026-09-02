use std::time::Duration;

use smithay::{
    reexports::wayland_server::{Client, Resource, protocol::wl_surface::WlSurface},
    utils::Rectangle,
    wayland::compositor::{Barrier, BufferAssignment, SurfaceAttributes, with_states},
};
use tracing::{debug, info, trace};

use crate::{desktop::ViewId, layout::LayoutRect};

use super::{
    SceneSurface, SceneViewImage, ShellState, SurfaceDamagePolicy,
    relayout::{ReadyRelayoutCandidate, ReadyRelayoutTopology, RetainedBackground},
};

mod readiness;
mod scene;
mod state;

use readiness::{
    ConfigureParticipant, configure_is_stale, paces_output, requires_configure_resend,
};
pub(super) use scene::{CoverKind, PresentedCover};
pub(super) use state::Presentation;
use state::{PresentedTarget, ProtocolTransition, SpecialPresentation, Transition};
pub(crate) use state::{ResizeCommitAction, ResizeTransactionTimerUpdate};

const RESIZE_TRANSACTION_TIMEOUT: Duration = Duration::from_millis(300);

impl ShellState {
    #[cfg(test)]
    pub(super) fn install_empty_held_presentation_for_test(&mut self) {
        self.presentation
            .presented
            .hold(Vec::new(), None, Vec::new(), Vec::new(), None);
    }

    #[cfg(test)]
    pub(super) fn has_held_presentation_for_test(&self) -> bool {
        self.presentation.presented.is_held()
    }

    pub(crate) fn presentation_transaction_is_active(&self) -> bool {
        self.presentation.is_active()
    }

    /// True while a staged round has released its participants but at least one
    /// of their commits has not been applied yet.
    ///
    /// Staging signals the barrier and queues every held client for release, so
    /// a participant whose commit carries no other blocker is applied in that
    /// same turn. A participant whose commit also carries an explicit-sync
    /// acquire point is applied only once its fence signals, which is normally
    /// a frame later. Between those two moments the desktop is mid-swap: the
    /// participants that landed already own their target buffer while the
    /// presentation still holds the source geometry, so a window that shrank
    /// no longer covers the slot it is drawn in. There is nothing to draw that
    /// frame that is not a mixture, and the last complete presentation is the
    /// renderer's source of truth until the replacement is ready, so the
    /// compositor keeps the frame it already has. The round's bounded timeout
    /// is the backstop.
    pub(crate) fn presentation_swap_is_incomplete(&self) -> bool {
        self.presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
            .is_some_and(ProtocolTransition::swap_is_incomplete)
    }

    /// The window a pointer release dropped, while the round carrying that
    /// drop has not started animating it yet.
    ///
    /// The grab retains that window's renderer image, and the motion the round
    /// installs retains it again, but between the two there is a fence in
    /// which nothing draws the view live at a rectangle worth caching: a
    /// released window commonly hangs over an output edge, because a wide
    /// window carried toward a narrow slot cannot be centred on the pointer
    /// and stay wholly on the output. The image was retired on exactly the
    /// frame the drop needed it, which is why a window dropped into a smaller
    /// slot used to reach that slot in one frame.
    ///
    /// A drop landing inside an older round's fence waits in the pending
    /// policy instead, so both are asked.
    pub(super) fn dropped_view_awaiting_relayout(&self) -> Option<ViewId> {
        self.pending_layout_reposition.dropped_view().or_else(|| {
            self.presentation
                .active
                .as_ref()
                .and_then(Transition::as_protocol)
                .and_then(|round| round.layout_reposition.dropped_view())
        })
    }

    /// The animating members of the transition, if it has handed off.
    pub(in crate::shell) fn visual_batch(&self) -> Option<&super::relayout::RelayoutBatch> {
        self.presentation
            .active
            .as_ref()
            .and_then(Transition::as_visual)
    }

    pub(in crate::shell) fn visual_batch_mut(
        &mut self,
    ) -> Option<&mut super::relayout::RelayoutBatch> {
        self.presentation
            .active
            .as_mut()
            .and_then(Transition::as_visual_mut)
    }

    /// Installs the visual phase of the transition that just handed off.
    pub(in crate::shell) fn install_visual_phase(&mut self, batch: super::relayout::RelayoutBatch) {
        self.presentation.active = Some(Transition::Visual(batch));
    }

    /// Retires the visual phase. A protocol round is never dropped here: the
    /// two phases share one slot precisely because they never overlap.
    pub(in crate::shell) fn clear_visual_phase(&mut self) {
        if self
            .presentation
            .active
            .as_ref()
            .is_some_and(|transition| transition.as_visual().is_some())
        {
            self.presentation.active = None;
        }
    }

    pub(super) fn resize_transaction_is_queued(&self) -> bool {
        self.presentation.queued
    }

    pub(super) fn reconfigure_popups_if_transaction_idle(&mut self) -> bool {
        if self.presentation.is_active() {
            return false;
        }
        self.reconfigure_popups_for_output();
        true
    }

    pub(super) fn capture_resize_presentation(&mut self) {
        self.settle_superseded_transitions(super::transition::ownership::CaptureSource::Topology);
        self.capture_resize_presentation_inner();
    }

    /// Keeps the pointer-controlled source visible after the tiled move overlay
    /// is cleared, including when an older sibling transaction is still active
    /// and the general capture path deliberately cannot replace its hold. The
    /// output is read after placement so a cross-output release transfers
    /// presentation ownership instead of exposing the old source-output hold.
    pub(super) fn retain_tiled_drop_release_presentation(
        &mut self,
        view_id: ViewId,
        outer: LayoutRect,
    ) {
        let content = outer.inset(self.desktop.border_width(view_id));
        let Some(output_name) = self
            .desktop
            .output_name_for_view(view_id)
            .map(str::to_owned)
        else {
            return;
        };
        let Some(appearance) = self.current_presented_appearance(view_id, outer) else {
            return;
        };
        let output_exclusive = self.motion_owns_output_presentation(view_id);
        self.presentation.presented.set_view(
            view_id,
            outer,
            content,
            output_name,
            output_exclusive,
            appearance,
        );
    }

    pub(super) fn capture_workspace_switch_presentation(&mut self) {
        self.settle_superseded_transitions(
            super::transition::ownership::CaptureSource::NumberedWorkspace,
        );
        self.capture_resize_presentation_inner();
    }

    pub(super) fn capture_special_workspace_presentation(&mut self) {
        self.settle_superseded_transitions(
            super::transition::ownership::CaptureSource::SpecialWorkspace,
        );
        self.capture_resize_presentation_inner();
    }

    fn capture_resize_presentation_inner(&mut self) {
        if self.presentation.is_active() {
            return;
        }
        // Audit before this capture mutates the settled state, so a divergence
        // left by the previous round is confirmed against unchanged client
        // content rather than against the topology about to replace it.
        self.audit_settled_presentation();
        self.capture_presentation_membership();
        let ids = self.views.iter().map(|view| view.id()).collect::<Vec<_>>();
        let targets = ids
            .into_iter()
            .filter_map(|id| {
                let (outer, content, output_name, output_exclusive) = self
                    .resize_accepted_target(id)
                    .map(|(outer, content, output, output_exclusive)| {
                        (outer, content, output.to_owned(), output_exclusive)
                    })
                    .or_else(|| {
                        self.movement_accepted_target(id).map(
                            |(outer, content, output, output_exclusive)| {
                                (outer, content, output.to_owned(), output_exclusive)
                            },
                        )
                    })
                    .or_else(|| {
                        // A view the live round is retaining has no motion of
                        // its own - being retained is precisely the statement
                        // that it is not moving - and the scene draws it at the
                        // rectangle that round captured. This is that same
                        // rectangle, so a capture during the round freezes what
                        // is on screen.
                        //
                        // Without it the chain reaches `logical`, which is
                        // where the desktop has decided the view is going. A
                        // monocle workspace gives every tiled view the full
                        // area, so the capture recorded a rectangle the view
                        // was never drawn at and holds no buffer for, and the
                        // next round animated it out of that rectangle: four
                        // views drawn at 2012x974 out of 1256x338 buffers.
                        //
                        // Deck is answered here too, since retention stopped
                        // belonging to the cover: it presents two slots, so no
                        // single view covers its workspace, but a round that
                        // stops presenting one of them retains it all the same.
                        // Its own residual is separate and still open; see
                        // `plan/LAYOUT-OCCLUSION-ANIMATION.md`.
                        let (outer, content) = self.retained_background_geometry(id)?;
                        let output_name = self
                            .presentation
                            .presented
                            .view(id)
                            .map(|presented| presented.output_name().to_owned())
                            .or_else(|| self.desktop.output_name_for_view(id).map(str::to_owned))?;
                        Some((outer, content, output_name, false))
                    })
                    .or_else(|| {
                        self.views.iter().find(|view| view.id() == id)?;
                        let presented = self.presentation.presented.view(id)?;
                        let (outer, content) = presented.target();
                        Some((
                            outer,
                            content,
                            presented.output_name().to_owned(),
                            presented.output_exclusive(),
                        ))
                    })
                    .or_else(|| {
                        Some((
                            self.desktop.target(id)?,
                            self.desktop.content_target(id)?,
                            self.desktop.output_name_for_view(id)?.to_owned(),
                            false,
                        ))
                    })?;
                Some((
                    id,
                    outer,
                    content,
                    output_name,
                    output_exclusive,
                    self.current_presented_appearance(id, outer)?,
                ))
            })
            .collect::<Vec<_>>();
        for (id, outer, content, output_name, output_exclusive, appearance) in targets {
            // Read before the settle below retires the transition that knows it.
            let drawn = self.resize_accepted_drawn(id);
            self.presentation.presented.set_view(
                id,
                outer,
                content,
                output_name,
                output_exclusive,
                appearance,
            );
            self.presentation.presented.set_view_drawn(id, drawn);
        }
        // A new held transaction starts from pixels the user actually saw, and
        // both motion kinds are frozen at the sample that produced them. The
        // round that follows replaces them; if none does, because the action
        // turned out to change nothing, `finish_resize_transactions` gives them
        // back their own clock rather than leaving the desktop on the frame
        // they were frozen at.
        self.hold_window_movements();
        self.hold_window_resizes();
    }

    /// The covering windows of `order`, which is one half of the global sample.
    fn presented_covers(&self, order: &[ViewId]) -> Vec<PresentedCover> {
        order
            .iter()
            .copied()
            .filter_map(|view| {
                let kind = if self.desktop.is_fullscreen(view) {
                    CoverKind::Fullscreen
                } else if self.desktop.is_maximized(view) {
                    CoverKind::Maximized
                } else if self.desktop.is_layout_cover(view) {
                    CoverKind::Layout
                } else {
                    return None;
                };
                Some(PresentedCover { view, kind })
            })
            .collect()
    }

    fn capture_presentation_membership(&mut self) {
        let order = self.presentation_order().collect::<Vec<_>>();
        let covers = self.presented_covers(&order);
        let special = order
            .iter()
            .copied()
            .filter(|id| self.presented_is_special(*id))
            .collect();
        let focus = self.desktop.focused();
        let overlay = self.current_special_presentation();
        self.presentation
            .presented
            .hold(order, focus, covers, special, overlay);
    }

    pub(super) fn stage_resize_transaction(&mut self) {
        if self.interactive_resize_is_active() {
            // Pointer release clears the live grab before the final client-
            // ready transaction necessarily completes. Retain direct ownership
            // until the complete transaction chain drains so that release can
            // never turn its final geometry into a cosmetic relayout.
            self.presentation.interactive_resize_pending = true;
        }
        if self.presentation.is_active() {
            self.presentation.queue_latest();
            return;
        }
        // A newly completed snapshot relayout or opening is not interruptible
        // until its first renderer-owned copy exists. Coalesce any actions
        // arriving in that short window and configure only the latest target
        // after every required frame is materialized.
        if !self.resize_destination_is_materialized()
            || !self.opening_presentations_are_materialized()
        {
            self.presentation.queue_latest();
            return;
        }
        self.begin_resize_transaction();
    }

    pub(super) fn stage_minimize_transaction(&mut self, id: ViewId, restoring: bool) {
        let begin_now = !self.presentation.is_active() && self.resize_destination_is_materialized();
        let barrier = self.presentation.queue_latest_with_blocker(None);
        self.bind_minimize_transaction(id, restoring, barrier);
        if begin_now {
            self.begin_resize_transaction();
        }
    }

    pub(crate) fn resume_queued_resize_transaction(&mut self) -> bool {
        if self.presentation.is_active() || !self.presentation.queued {
            return false;
        }
        if !self.resize_destination_is_materialized()
            || !self.opening_presentations_are_materialized()
        {
            return false;
        }
        // A queued request never captured. It arrived while a round was
        // fencing, which is the one phase the capture path deliberately cannot
        // replace the hold in, so the request reached this point owning no
        // source of its own. The predecessor has since handed off and installed
        // its target as the hold, while the renderer is drawing the motion that
        // target started. Capturing here is what the request would have done
        // had it arrived a frame later: it freezes that motion at its accepted
        // sample so this round travels from the geometry on screen instead of
        // from the target the handoff just recorded.
        if self.visual_batch().is_some() {
            self.capture_resize_presentation_inner();
        }
        self.presentation.queued = false;
        self.begin_resize_transaction();
        true
    }

    /// Keeps the source tile visually covered while the live root is lifted
    /// into the interactive-move overlay and its siblings wait for configure.
    /// The renderer already retains a whole-object snapshot for every tiled
    /// root; this presentation freezes that copy until the reflow barrier.
    pub(super) fn begin_vacated_slot_presentation(&mut self, view_id: ViewId) -> bool {
        if let Some(index) = self.presentation.outgoing.iter().position(|presentation| {
            presentation.kind().is_vacated_slot() && presentation.view_id() == view_id
        }) {
            let barrier = self.presentation.queue_latest_with_blocker(None);
            self.presentation.outgoing[index].rebind(Some(barrier));
            return true;
        }
        let Some((outer, content, output_name)) =
            self.presentation.presented.view(view_id).map(|presented| {
                let (outer, content) = presented.target();
                (outer, content, presented.output_name().to_owned())
            })
        else {
            return false;
        };
        let handoff = super::transition::open::OpenCloseHandoff {
            interrupted_opening: false,
            alpha: 1.0,
            outer,
            content,
            anchor: outer,
            scale: 1.0,
            offset: (0, 0),
        };
        let Some(mut effects) = self.capture_closing_visuals(view_id, &output_name, &handoff)
        else {
            return false;
        };
        // A vacated-slot image and its live dragged window coexist in one
        // scene. Their backdrop effects therefore are two render-element
        // instances even though both originated from one view. Reusing the
        // live effect identity makes Smithay treat them as duplicates and
        // discard framebuffer-effect caching for every frame of the grab.
        // Detached close/minimize images replace their live view and keep the
        // original identity; only this simultaneous copy needs its own.
        for effect in &mut effects {
            effect.id = smithay::backend::renderer::element::Id::new();
        }
        let special = self.presented_is_special(view_id);
        let generation = self.next_generation();
        let barrier = self.presentation.queue_latest_with_blocker(None);
        self.presentation
            .outgoing
            .push(super::OutgoingPresentation::new(
                view_id,
                output_name,
                super::OutgoingKind::VacatedSlot,
                Some(barrier),
                0,
                special,
                effects,
                super::transition::visibility::WindowVisibilityFade::new(generation, outer, None),
            ));
        true
    }

    pub(crate) fn handle_close_pre_commit(&mut self, surface: &WlSurface) -> ResizeCommitAction {
        if !has_pending_buffer_removal(surface) {
            return ResizeCommitAction::None;
        }
        let block_commit = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .is_some_and(|view| !view.is_x11());
        let barrier = self.begin_close_presentation(surface, block_commit);
        if block_commit {
            barrier.map_or(ResizeCommitAction::None, ResizeCommitAction::Block)
        } else {
            ResizeCommitAction::None
        }
    }

    pub(super) fn handle_close_destroy(&mut self, surface: &WlSurface) {
        self.begin_close_presentation(surface, false);
    }

    fn begin_close_presentation(
        &mut self,
        surface: &WlSurface,
        block_commit: bool,
    ) -> Option<Barrier> {
        let view_id = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(|view| view.id())?;
        let opening = self.take_open_fade_for_close(view_id);
        if !self.desktop.is_visible(view_id)
            || !self
                .presentation_order()
                .any(|candidate| candidate == view_id)
        {
            return None;
        }
        // Freeze the last accepted move/resize geometry into presented_target
        // before retiring its transition. The renderer close cache contains
        // pixels and border at that same submitted geometry; sampling the
        // logical target here would detach effects and damage from the image.
        //
        // A close during the newcomer's opening is the one exception: its
        // siblings may still own the coordinated map reflow. Interrupting
        // that reflow and immediately freezing another growth destination can
        // preserve a target-sized buffer whose newly exposed pixels have not
        // yet appeared on screen. Normalize only that superseded sibling
        // reflow first. The closing object keeps its accepted opening pose in
        // `opening`, so the open-to-close handoff remains continuous.
        if opening.interrupted_opening {
            self.settle_window_relayout();
        }
        self.capture_resize_presentation();
        self.settle_window_movements();
        self.settle_window_resizes();
        let source_rank = self
            .presentation_order()
            .position(|candidate| candidate == view_id)?;
        let outer = opening.outer;
        let output_name = self.presented_output_name(view_id).map(str::to_owned)?;
        let held_focus = self
            .presented_focus()
            .unwrap_or_else(|| self.desktop.focused())
            == Some(view_id);
        let special = self.presented_is_special(view_id);
        let effects = self.capture_closing_visuals(view_id, &output_name, &opening)?;
        let close_spec = self.animations.window_close();
        let fade_spec =
            (self.animations.enabled() && close_spec.enabled() && !close_spec.duration().is_zero())
                .then_some(close_spec);
        let generation = self.next_generation();

        if !self.desktop.begin_close_reflow(view_id) {
            self.finish_resize_transactions();
            return None;
        }

        let client = block_commit.then(|| surface.client()).flatten();
        let begin_transaction = !self.presentation.is_active();
        let barrier = self.presentation.queue_latest_with_blocker(client);
        self.presentation
            .outgoing
            .push(super::OutgoingPresentation::new(
                view_id,
                output_name,
                super::OutgoingKind::Closing { held_focus },
                Some(barrier.clone()),
                source_rank,
                special,
                effects,
                super::transition::visibility::WindowVisibilityFade::new(
                    generation, outer, fade_spec,
                ),
            ));
        // Install the detached owner before a transaction that has no configure
        // participants can complete synchronously. Relayout admission must be
        // able to prove that every removed source member is already covered.
        if begin_transaction {
            self.begin_resize_transaction();
        }
        if barrier.is_signaled() {
            self.handoff_close_presentations(&barrier);
            trace!(
                ?view_id,
                "close presentation completed without an asynchronous hold"
            );
            return None;
        }
        trace!(
            ?view_id,
            "holding closing presentation for workspace reflow"
        );
        Some(barrier)
    }

    pub(super) fn capture_closing_visuals(
        &mut self,
        view_id: ViewId,
        output_name: &str,
        opening: &super::transition::open::OpenCloseHandoff,
    ) -> Option<Vec<super::SceneBlur>> {
        let index = self.views.iter().position(|view| view.id() == view_id)?;
        let appearance = self.presented_appearance(&self.views[index]);
        let root_scene = SceneSurface {
            surface: self.views[index].root_surface().clone(),
            location: self.views[index].surface_location(opening.content),
            clip: Some(Rectangle::new(
                opening.content.location.into(),
                opening.content.size.into(),
            )),
            visibility: None,
            output_name: output_name.to_owned(),
            image: SceneViewImage::Refresh(view_id.into()),
            damage_policy: if self.views[index].is_x11() {
                SurfaceDamagePolicy::FullOnFractionalScale
            } else {
                SurfaceDamagePolicy::Tracked
            },
            rounding: self.scene_rounding(appearance.corner_radius(), opening.content),
            opacity: appearance.opacity(),
            protocol_blur: self.protocol_blur_for_appearance(appearance),
            optimized_blur_source: false,
            exclusive_output: false,
            special: self.presented_is_special(view_id),
        };
        let mut effects = root_scene.retained_protocol_blurs();
        if effects.is_empty()
            && let Some(effect) =
                self.scene_blur_for_view(index, opening.content, appearance, output_name)
        {
            effects.push(effect);
        }
        for effect in &mut effects {
            effect.alpha *= opening.alpha;
            super::hit_test::project_window_blur(
                effect,
                opening.anchor,
                opening.scale,
                opening.offset,
            );
        }
        Some(effects)
    }

    pub(super) fn finish_resize_transactions(&mut self) {
        if self.presentation.is_active() {
            return;
        }
        // The chain has drained, so every visible view should already agree
        // with its protocol state. This is the first of the audit's two
        // settled observations; the next capture confirms it.
        self.audit_settled_presentation();
        if self.presentation.deferred_configure {
            self.presentation.deferred_configure = false;
            self.sync_toplevel_configures_now();
        }
        if held_transaction_chain_is_idle(
            self.presentation.queued,
            self.direct_manipulation_is_active(),
        ) {
            self.clear_presented_targets();
            self.presentation.interactive_resize_pending = false;
        }
        // Nothing is active and nothing is queued, so any motion still held is
        // one this action's capture froze and then did not use. It has to run
        // again here: a held motion asks for no frame, so no later frame will
        // reach it.
        if !self.presentation.queued && self.resume_ownerless_motions() {
            self.presentation_redraw = true;
        }
    }

    fn interactive_resize_is_active(&self) -> bool {
        self.tiled_resize.is_some() || self.floating_resize.is_some()
    }

    fn direct_manipulation_is_active(&self) -> bool {
        self.interactive_resize_is_active() || self.desktop.move_overlay().is_some()
    }

    pub(crate) fn handle_resize_pre_commit(&mut self, surface: &WlSurface) -> ResizeCommitAction {
        let Some(view_index) = self
            .views
            .iter()
            .position(|view| view.root_surface() == surface)
        else {
            return ResizeCommitAction::None;
        };
        let view_id = self.views[view_index].id();
        let is_x11 = self.views[view_index].is_x11();
        let Some(evidence) = self.views[view_index].pending_commit_evidence() else {
            return ResizeCommitAction::None;
        };
        let (generation, blocked) = {
            let Some(active) = self
                .presentation
                .active
                .as_mut()
                .and_then(Transition::as_protocol_mut)
            else {
                return ResizeCommitAction::None;
            };
            // Tracked until the commit is applied: a pre-commit hook proves
            // only that the pending state covers the target, and another
            // blocker on the same commit can hold it past the next render.
            let Some(fence) = active.satisfy_pending(view_id, evidence) else {
                trace!(
                    ?view_id,
                    ?evidence,
                    "resize transaction commit does not cover its target yet"
                );
                return ResizeCommitAction::None;
            };
            trace!(
                ?view_id,
                required = ?fence,
                committed = ?evidence,
                remaining = active.waiting_len(),
                generation = active.generation,
                "resize transaction participant is ready"
            );
            if !active.waiting_is_empty() {
                if is_x11 {
                    // Every X11 root belongs to the same Wayland client. The
                    // growth configure covers the held and target axes, so the
                    // new buffer can commit under the old clip without
                    // serializing unrelated X11 roots behind a client queue.
                    return ResizeCommitAction::None;
                }
                if let Some(client) = surface.client() {
                    active.blocked_clients.record(client);
                }
                return ResizeCommitAction::Block(active.barrier.clone());
            }
            let generation = active.generation;
            let Some(blocked) = active.stage() else {
                return ResizeCommitAction::None;
            };
            (generation, blocked)
        };
        // Release the participants held behind the barrier now so their queued
        // commits can be applied in this dispatch round. The transaction stays
        // active, and its bounded timeout keeps running, until every applied
        // commit is observed.
        self.presentation.release_clients(blocked);
        trace!(
            generation,
            applying = self
                .presentation
                .active
                .as_ref()
                .and_then(Transition::as_protocol)
                .map_or(0, ProtocolTransition::applying_len),
            "staged synchronized resize transaction"
        );
        ResizeCommitAction::None
    }

    /// Observes a surface commit that Smithay has already applied. A staged
    /// transaction hands off only once every participant's committed content
    /// covers its target, so the renderer's destination snapshot cannot be
    /// built from a superseded buffer.
    pub(super) fn handle_resize_applied_commit(&mut self, view_id: ViewId) {
        let Some(evidence) = self
            .views
            .iter()
            .find(|view| view.id() == view_id)
            .and_then(super::View::applied_commit_evidence)
        else {
            return;
        };
        let generation = {
            let Some(active) = self
                .presentation
                .active
                .as_mut()
                .and_then(Transition::as_protocol_mut)
            else {
                return;
            };
            if !active.retire_applied(view_id, evidence) {
                return;
            }
            if !active.is_ready_for_handoff() {
                return;
            }
            active.generation
        };
        self.complete_resize_transaction(generation, false);
    }

    pub(crate) fn take_resize_transaction_timer_update(&mut self) -> ResizeTransactionTimerUpdate {
        self.presentation.take_timer_update()
    }

    pub(crate) fn handle_resize_transaction_timeout(&mut self, generation: u64) {
        let current = self
            .presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
            .map(|active| active.generation);
        if current == Some(generation) {
            self.complete_resize_transaction(generation, true);
        }
    }

    pub(crate) fn take_released_resize_clients(&mut self) -> Vec<Client> {
        self.presentation.take_released_clients()
    }

    pub(crate) fn resize_transaction_paces_surface_on_output(
        &self,
        surface: &WlSurface,
        output_name: &str,
    ) -> bool {
        let Some(active) = self
            .presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
        else {
            return false;
        };
        let Some(view) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
        else {
            return false;
        };
        paces_output(
            active
                .pacing_participants()
                .any(|participant| participant.view_id == view.id()),
            self.presentation
                .presented
                .view(view.id())
                .map(super::transaction::scene::PresentedView::output_name),
            active.target_output(view.id()),
            output_name,
        )
    }

    pub(crate) fn resize_transaction_pacing_surfaces(&self, output_name: &str) -> Vec<WlSurface> {
        let Some(active) = self
            .presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
        else {
            return Vec::new();
        };
        active
            .pacing_participants()
            .filter_map(|participant| {
                let view = self
                    .views
                    .iter()
                    .find(|view| view.id() == participant.view_id)?;
                paces_output(
                    true,
                    self.presentation
                        .presented
                        .view(participant.view_id)
                        .map(scene::PresentedView::output_name),
                    active.target_output(participant.view_id),
                    output_name,
                )
                .then(|| view.root_surface().clone())
            })
            .collect()
    }

    pub(crate) fn resize_transaction_paces_output(&self, output_name: &str) -> bool {
        let Some(active) = self
            .presentation
            .active
            .as_ref()
            .and_then(Transition::as_protocol)
        else {
            return false;
        };
        active.pacing_participants().any(|participant| {
            self.views
                .iter()
                .find(|view| view.id() == participant.view_id)
                .is_some_and(|_| {
                    paces_output(
                        true,
                        self.presentation
                            .presented
                            .view(participant.view_id)
                            .map(scene::PresentedView::output_name),
                        active.target_output(participant.view_id),
                        output_name,
                    )
                })
        })
    }

    pub(super) fn forget_resize_view(&mut self, view_id: ViewId) {
        self.forget_audited_view(view_id);
        let current_focus = self.desktop.focused();
        self.presentation.presented.forget(view_id, current_focus);
        let presented_order = self.presentation.presented.order().map(<[ViewId]>::to_vec);
        let Some(active) = self
            .presentation
            .active
            .as_mut()
            .and_then(Transition::as_protocol_mut)
        else {
            return;
        };
        active.forget(view_id, current_focus);
        // Resource destruction can remove the detached close owner from both
        // held and target orders before the survivor transaction completes.
        // Recompute membership from the orders that still exist; retaining the
        // original topology bit would misclassify a survivor-only resize as an
        // uncovered removal and force its immediate endpoint.
        let ready_membership = active
            .target
            .order()
            .iter()
            .copied()
            .filter(|id| !self.desktop.is_closing(*id))
            .collect::<Vec<_>>();
        active.topology_changed =
            presentation_membership_changed(presented_order.as_deref(), &ready_membership);
        if active.waiting_is_empty() && active.applying_len() == 0 {
            let generation = active.generation;
            self.complete_resize_transaction(generation, false);
        }
    }

    /// Records where a transformed transition last drew this view, before that
    /// transition is retired and the rectangle is lost with it.
    pub(super) fn record_presented_drawn(
        &mut self,
        view_id: ViewId,
        drawn: super::transition::resize::ResizeGeometry,
    ) {
        self.presentation
            .presented
            .set_view_drawn(view_id, Some(drawn));
    }

    /// Where a transformed transition last drew this view, recorded before it
    /// was retired so a later freeze holds the image rather than the slot.
    pub(super) fn presented_drawn(
        &self,
        view_id: ViewId,
    ) -> Option<super::transition::resize::ResizeGeometry> {
        self.presentation
            .presented
            .view(view_id)
            .and_then(super::transaction::scene::PresentedView::drawn)
    }

    /// The rectangle a view may honestly be *retained* at.
    ///
    /// Retention draws a view the round has stopped presenting as a still
    /// picture, out of whatever buffer it already holds, and never configures
    /// it. So it must be able to paint what it is given. A layout that presents
    /// fewer views than it holds configures the ones it hides at the full slot
    /// and places them directly, deliberately without a fence: they receive no
    /// frame callbacks and never draw that size, while the presentation records
    /// it. Retaining such a view paints unpainted slot area, which is the
    /// artifact retention exists to remove: an instrumented deck arrival showed
    /// exactly that view, recorded at a 1412-tall slot while its client had
    /// committed 696.
    ///
    /// Retain nothing for it instead, which is exactly what happened before
    /// backgrounds were retained at all. Whether that recorded rectangle should
    /// exist is residual 1 in `plan/LAYOUT-OCCLUSION-ANIMATION.md`, which is
    /// open for deck and must not be solved from here.
    fn retainable_presentation(&self, view_id: ViewId) -> Option<(LayoutRect, LayoutRect)> {
        let (outer, content) = self.presented_target(view_id)?;
        let committed = self
            .views
            .iter()
            .find(|view| view.id() == view_id)?
            .committed_size();
        super::audit::covers(content.size, committed).then_some((outer, content))
    }

    pub(super) fn presented_target(&self, view_id: ViewId) -> Option<(LayoutRect, LayoutRect)> {
        let view = self.views.iter().find(|view| view.id() == view_id)?;
        let logical = || {
            Some((
                self.desktop.target(view_id)?,
                self.desktop.content_target(view_id)?,
            ))
        };
        let move_overlay = (self.desktop.move_overlay() == Some(view_id))
            .then(logical)
            .flatten();
        let held = self
            .presentation
            .presented
            .view(view_id)
            .map(scene::PresentedView::target);
        let _ = view;
        select_presented_target(move_overlay, held, logical())
    }

    pub(super) fn set_presented_view(
        &mut self,
        view_id: ViewId,
        outer: LayoutRect,
        content: LayoutRect,
        output_name: String,
        output_exclusive: bool,
        appearance: super::appearance::PresentedAppearance,
    ) {
        self.presentation.presented.set_view(
            view_id,
            outer,
            content,
            output_name,
            output_exclusive,
            appearance,
        );
    }

    /// Restyles a held view without disturbing its geometry or the round.
    pub(super) fn replace_presented_appearance_decision(
        &mut self,
        view_id: ViewId,
        decision: super::appearance::AppearanceDecision,
    ) {
        self.presentation
            .presented
            .replace_appearance_decision(view_id, decision);
    }

    pub(super) fn replace_presented_appearance_blur(
        &mut self,
        view_id: ViewId,
        blur: sweets_config::BlurConfig,
        blur_epoch: u64,
    ) {
        self.presentation
            .presented
            .replace_appearance_blur(view_id, blur, blur_epoch);
    }

    /// The held geometry for one view, without the live fallbacks that
    /// [`Self::presented_target`] applies.
    pub(super) fn presented_view_target(
        &self,
        view_id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect)> {
        self.presentation
            .presented
            .view(view_id)
            .map(scene::PresentedView::target)
    }

    pub(super) fn presented_appearance_for(
        &self,
        view_id: ViewId,
    ) -> Option<super::appearance::PresentedAppearance> {
        self.presentation
            .presented
            .view(view_id)
            .map(scene::PresentedView::appearance)
    }

    pub(super) fn presented_view_output_exclusive(&self, view_id: ViewId) -> bool {
        self.presentation
            .presented
            .view(view_id)
            .is_some_and(scene::PresentedView::output_exclusive)
    }

    pub(super) fn presented_output_name(&self, view_id: ViewId) -> Option<&str> {
        self.views.iter().find(|view| view.id() == view_id)?;
        self.presentation
            .presented
            .view(view_id)
            .map(scene::PresentedView::output_name)
            .or_else(|| self.desktop.output_name_for_view(view_id))
    }

    pub(super) fn presentation_order(&self) -> std::vec::IntoIter<ViewId> {
        let order = if let Some(presented) = self.presentation.presented.order() {
            presented.to_vec()
        } else if let Some(relayout) = self.relayout_presentation_order() {
            relayout
        } else {
            self.desktop.stacking_top_to_bottom().collect()
        };
        // A moving root can intersect a different output before ownership changes
        // Its source output's discovery position must not decide destination stacking
        move_overlay_order(order.into_iter(), self.desktop.move_overlay())
            .collect::<Vec<_>>()
            .into_iter()
    }

    pub(super) fn presented_focus(&self) -> Option<Option<ViewId>> {
        self.presentation.presented.focus()
    }

    pub(super) fn presented_is_special(&self, view_id: ViewId) -> bool {
        self.special_workspace_transition_contains(view_id)
            || self
                .presentation
                .presented
                .is_special(view_id)
                .unwrap_or_else(|| self.desktop.special_workspace_contains(view_id))
    }

    pub(super) fn presented_special_output(&self) -> Option<(&str, LayoutRect)> {
        if let Some(presentation) = self.special_workspace_transition_output() {
            return Some(presentation);
        }
        if let Some(overlay) = self.presentation.presented.special_overlay() {
            return overlay
                .map(|presentation| (presentation.output_name.as_str(), presentation.bounds));
        }
        self.desktop.special_workspace_output()
    }

    fn current_special_presentation(&self) -> Option<SpecialPresentation> {
        self.desktop
            .special_workspace_output()
            .map(|(output_name, bounds)| SpecialPresentation {
                output_name: output_name.to_owned(),
                bounds,
            })
    }

    fn begin_resize_transaction(&mut self) {
        let layout_reposition = std::mem::take(&mut self.pending_layout_reposition);
        let queued_barrier = self.presentation.queued_barrier.take();
        let queued_blocked_clients = std::mem::take(&mut self.presentation.queued_blocked_clients);
        let presented_order = self.presentation.presented.order().map(<[ViewId]>::to_vec);
        let targets = self
            .views
            .iter()
            .filter_map(|view| {
                let id = view.id();
                let target = PresentedTarget {
                    outer: self.desktop.target(id)?,
                    content: self.desktop.content_target(id)?,
                    output_name: self.desktop.output_name_for_view(id)?.to_owned(),
                };
                // Equal geometry is not sufficient when a hidden view re-enters:
                // its current client buffer may no longer cover the saved slot.
                let entering_presentation = presented_order
                    .as_deref()
                    .is_some_and(|order| !order.contains(&id));
                let held = self.presentation.presented.view(id);
                let presented = held
                    .map(scene::PresentedView::target)
                    .or_else(|| entering_presentation.then_some((target.outer, target.content)))?;
                let presented_output = held
                    .map(scene::PresentedView::output_name)
                    .unwrap_or(target.output_name.as_str());
                // A superseded round already configured this view even though
                // nothing it produced was ever presented. Geometry that settles
                // back on the held presentation would otherwise leave the
                // client owning that intermediate configure permanently.
                let stale_configure = self.desktop.is_visible(id)
                    && configure_is_stale(
                        entering_presentation,
                        view.configured_content_size(),
                        protocol_target_size(view.is_x11(), presented.1, target.content),
                    );
                (presented != (target.outer, target.content)
                    || presented_output != target.output_name
                    || entering_presentation
                    || stale_configure)
                    .then_some((
                        id,
                        target,
                        presented,
                        entering_presentation,
                        stale_configure,
                    ))
            })
            .collect::<Vec<_>>();
        if targets.is_empty() {
            debug!("relayout skipped because no view diverges from the held presentation");
            let source_order = self.presentation_order().collect::<Vec<_>>();
            let target_order = self.desktop.stacking_top_to_bottom().collect::<Vec<_>>();
            self.presentation.queued = false;
            let barrier = queued_barrier.unwrap_or_else(|| Barrier::new(false));
            barrier.signal();
            self.handoff_close_presentations(&barrier);
            self.presentation.release_clients(queued_blocked_clients);
            let workspace = self.handoff_workspace_transitions(&source_order, &target_order, false);
            match workspace {
                super::transition::ownership::WorkspaceHandoff::Numbered => {
                    self.settle_window_relayout();
                    self.settle_window_open_fades();
                }
                super::transition::ownership::WorkspaceHandoff::Special => {
                    self.settle_window_relayout();
                }
                super::transition::ownership::WorkspaceHandoff::None => {
                    self.begin_ready_open_fades(&source_order, &target_order, true, &barrier);
                }
            }
            self.finish_resize_transactions();
            self.flush_deferred_x11_configures();
            return;
        }

        let mut waiting = Vec::new();
        for (view_id, target, presented, entering_presentation, stale_configure) in &targets {
            let view = self.views.iter().find(|view| view.id() == *view_id);
            let committed_size = view.and_then(|view| view.committed_size());
            let x11_protocol_target = view
                .filter(|view| view.is_x11())
                .map(|_| x11_covering_target(presented.1, target.content));
            let required_size = x11_protocol_target
                .map(|target| target.size)
                .unwrap_or(target.content.size);
            // A stale configure is a size change from the client's point of
            // view even when the held presentation already matches the target.
            let size_changed = presented.1.size != target.content.size || *stale_configure;
            let mut emission = self.sync_toplevel_configure_to_with_x11_target(
                *view_id,
                Some(target.content),
                x11_protocol_target,
            );
            if emission.is_none()
                && requires_configure_resend(
                    *entering_presentation,
                    size_changed,
                    target.content.size,
                    committed_size,
                )
            {
                emission = self
                    .views
                    .iter()
                    .find(|view| view.id() == *view_id)
                    .and_then(|view| view.resend_configure());
            }
            // A destination outside the visible presentation cannot answer a
            // fence. It receives no frame callbacks, so a client may
            // acknowledge the configure and redraw only once it is shown
            // again; holding the visible round for it would spend the whole
            // bounded timeout without changing one presented pixel. The reveal
            // path fences it as an entering participant instead.
            if let Some(emission) = emission
                && self.desktop.is_visible(*view_id)
                && emission.requires_fence(
                    size_changed,
                    *entering_presentation,
                    target.content.size,
                    committed_size,
                )
            {
                waiting.push(ConfigureParticipant {
                    view_id: *view_id,
                    fence: emission.fence(required_size),
                });
            }
        }

        let order = self.desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        let ready_membership = order
            .iter()
            .copied()
            .filter(|id| !self.desktop.is_closing(*id))
            .collect::<Vec<_>>();
        let topology_changed =
            presentation_membership_changed(presented_order.as_deref(), &ready_membership);
        let generation = self.presentation.next_generation();
        let active = ProtocolTransition {
            generation,
            barrier: queued_barrier.unwrap_or_else(|| Barrier::new(false)),
            topology_changed,
            targets: targets
                .into_iter()
                .map(|(view_id, target, ..)| (view_id, target))
                .collect(),
            target: scene::TargetMembership::new(
                order,
                self.desktop.focused(),
                self.desktop
                    .stacking_top_to_bottom()
                    .filter(|id| self.desktop.special_workspace_contains(*id))
                    .collect(),
                self.current_special_presentation(),
            ),
            waiting,
            applying: Vec::new(),
            staged: false,
            blocked_clients: queued_blocked_clients,
            layout_reposition,
        };
        let waiting = active.waiting_len();
        self.presentation.active = Some(Transition::Protocol(active));
        self.presentation.queued = false;
        if waiting == 0 {
            self.complete_resize_transaction(generation, false);
            return;
        }

        self.presentation.timer_update = ResizeTransactionTimerUpdate::Schedule {
            generation,
            delay: RESIZE_TRANSACTION_TIMEOUT,
        };
        trace!(
            generation,
            waiting, "started synchronized resize transaction"
        );
    }

    fn complete_resize_transaction(&mut self, generation: u64, timed_out: bool) {
        let Some(Transition::Protocol(active)) = self.presentation.active.take() else {
            return;
        };
        if active.generation != generation {
            self.presentation.active = Some(Transition::Protocol(active));
            return;
        }

        let queued_completion = self.presentation.queued;
        let interactive_resize = interactive_resize_completion(
            self.interactive_resize_is_active(),
            self.presentation.interactive_resize_pending,
        );
        let direct_manipulation = direct_manipulation_completion(
            interactive_resize,
            self.desktop.move_overlay().is_some(),
        );
        if timed_out {
            self.log_resize_transaction_timeout(&active);
        }
        let ready = active.is_ready_for_handoff();
        if should_skip_superseded_completion(queued_completion, direct_manipulation, ready) {
            // This round never satisfied its fence, so nothing it produced can
            // be presented: no participant holds a buffer covering its target.
            // Keep the last presentation the user actually saw and transfer
            // lifecycle owners directly to the newest barrier.
            let next_barrier = self.presentation.queued_barrier();
            self.rebind_outgoing_presentations(&active.barrier, &next_barrier);
            debug!(
                generation,
                members = active.targets.len(),
                "relayout skipped because an unready round was superseded"
            );
            active.barrier.signal();
            self.presentation.release_clients(active.blocked_clients);
            self.presentation.timer_update = ResizeTransactionTimerUpdate::Cancel;
            self.resume_queued_resize_transaction();
            return;
        }
        let source_order = self.presentation_order().collect::<Vec<_>>();
        let target_order = active.target.order().to_vec();
        let source_covers = self
            .presentation
            .presented
            .covers()
            .map(<[PresentedCover]>::to_vec)
            .unwrap_or_default();
        let target_covers = self.presented_covers(&target_order);
        let recomposing = recomposing_views(&source_covers, &target_covers);
        let candidates = active
            .targets
            .iter()
            .filter_map(|(view_id, target)| {
                let opening = self.open_accepted_presentation(*view_id);
                // The source is the slot, never the pose: see
                // `OpenAcceptedPresentation`. An opening's slot is exactly the
                // presented target, because that is what map admission held.
                let (source_outer, source_content) = self.presented_target(*view_id)?;
                // An interrupted crossing motion is still presented on the
                // output its previous leg began from. A reversal must own the
                // output the window has logically reached instead, or it names
                // the same output as both ends and vanishes across the seam.
                let source_output = active
                    .layout_reposition
                    .keyboard_source_output(*view_id)
                    .or_else(|| self.presented_output_name(*view_id))?
                    .to_owned();
                let view = self.views.iter().find(|view| view.id() == *view_id)?;
                // A residual already in flight is carried rather than settled,
                // so a third window opening mid-handover cannot pop.
                let residual = opening.map_or_else(
                    || self.resize_accepted_residual(*view_id),
                    |opening| Some(opening.residual),
                );
                let source_visual = self
                    .resize_accepted_visual(*view_id)
                    .unwrap_or_else(|| self.presented_appearance(view).into());
                let source_visual = opening.map_or(source_visual, |opening| {
                    source_visual.during_opening(opening.fade, opening.scale)
                });
                let target_appearance =
                    self.current_presented_appearance(*view_id, target.outer)?;
                Some(ReadyRelayoutCandidate {
                    id: *view_id,
                    source_outer,
                    source_content,
                    source_output,
                    source_visual,
                    target_outer: target.outer,
                    target_content: target.content,
                    target_visual: target_appearance.into(),
                    residual,
                    recomposes: recomposing.contains(view_id),
                })
            })
            .collect::<Vec<_>>();
        // An opening whose slot this round replaces has been superseded: its
        // accepted sample is now the relayout's source, and section 4.4 retires
        // the superseded transition whole rather than letting it contribute a
        // second sample for the view.
        let superseded_openings = candidates
            .iter()
            .filter(|candidate| candidate.changes_geometry())
            .map(|candidate| candidate.id)
            .collect::<Vec<_>>();
        for view in &mut self.views {
            if superseded_openings.contains(&view.id()) {
                view.open = None;
            }
        }
        let source_cover = workspace_cover_views(&source_covers);
        let target_cover = workspace_cover_views(&target_covers);
        let workspace_cover = workspace_cover_retention(
            &source_order,
            &target_order,
            &source_cover,
            &target_cover,
            |first, second| {
                self.desktop.workspace_for_view(first) == self.desktop.workspace_for_view(second)
            },
            |id| {
                self.desktop.is_mapped(id)
                    && !self.desktop.is_closing(id)
                    && !self.desktop.is_minimized(id)
                    && self.views.iter().any(|view| view.id() == id)
            },
            |id| self.presented_target(id),
        );
        let detached_closing = self
            .outgoing_of(super::OutgoingKind::is_closing)
            .filter(|closing| closing.barrier_is(&active.barrier))
            .map(super::OutgoingPresentation::view_id)
            .collect::<Vec<_>>();
        let detached_minimizing = self.detached_minimize_removals(&active.barrier);
        let removal_topology_covered = covered_detached_topology_removal(
            &source_order,
            &target_order,
            &detached_closing,
            &detached_minimizing,
        );
        active.barrier.signal();
        self.handoff_close_presentations(&active.barrier);
        let (order, focus, special, special_overlay) = active.target.into_hold_parts();
        self.presentation
            .presented
            .hold(order, focus, target_covers, special, special_overlay);
        for (view_id, target) in active.targets {
            let appearance = self.current_presented_appearance(view_id, target.outer);
            if self.views.iter().any(|view| view.id() == view_id) {
                if let Some(appearance) = appearance {
                    self.presentation.presented.set_view(
                        view_id,
                        target.outer,
                        target.content,
                        target.output_name,
                        false,
                        appearance,
                    );
                }
            }
        }
        let workspace = self.handoff_workspace_transitions(&source_order, &target_order, timed_out);
        let workspace_animation = workspace != super::transition::ownership::WorkspaceHandoff::None;
        let opening_topology = match workspace {
            super::transition::ownership::WorkspaceHandoff::Numbered => {
                self.settle_window_relayout();
                self.settle_window_open_fades();
                false
            }
            super::transition::ownership::WorkspaceHandoff::Special => {
                self.settle_window_relayout();
                false
            }
            super::transition::ownership::WorkspaceHandoff::None => self.begin_ready_open_fades(
                &source_order,
                &target_order,
                !timed_out,
                &active.barrier,
            ),
        };
        if should_begin_relayout(workspace_animation, interactive_resize) {
            let changed = candidates
                .iter()
                // A relayout may only transform objects that belonged to the
                // displayed source presentation. Newly visible windows own
                // their opening/restore effect (or appear ready at the final
                // target when that family is disabled); treating their seeded
                // final target as an old visual source can invalidate the
                // complete sibling resize batch during rapid maps.
                .filter(|candidate| participates_in_relayout(&source_order, candidate.id))
                .filter(|candidate| candidate.changes_geometry())
                .cloned()
                .collect::<Vec<_>>();
            // The cover branch answers first, and monocle now reaches it: one
            // view its layout presents alone is a workspace cover in every
            // sense that matters here, so it retains its siblings underneath
            // while it grows rather than leaving them at handoff. That is the
            // whole of why entering monocle reads like maximizing.
            //
            // The occlusion exemption below is what remains - a membership
            // change with no single view covering, which is every promotion of
            // a monocle top and every deck change. `maximize-reversal` and
            // `fullscreen-reversal` prove the older path through this branch is
            // unchanged.
            let topology = if let Some(retained) = workspace_cover {
                ReadyRelayoutTopology::Stable(retained)
            } else if active.topology_changed
                && !opening_topology
                && !removal_topology_covered
                && !occluded_membership_change(&self.desktop, &source_order, &target_order)
            {
                ReadyRelayoutTopology::Unsafe
            } else {
                ReadyRelayoutTopology::Stable(occluded_retention(
                    &self.desktop,
                    &source_order,
                    &target_order,
                    |id| self.retainable_presentation(id),
                ))
            };
            self.begin_ready_relayout(
                source_order,
                target_order,
                changed,
                topology,
                !timed_out,
                active.layout_reposition,
            );
        } else {
            // The other reason a round can end with nothing moving, and the
            // last one on this path that said nothing about itself. A workspace
            // animation owning the round is ordinary; an interactive resize
            // still owning it after the grab looks identical on screen to an
            // animation that was cancelled.
            debug!(
                workspace_animation,
                interactive_resize, "relayout skipped because another owner holds the round"
            );
            self.settle_window_relayout();
        }
        self.reconfigure_popups_for_output();
        self.presentation.release_clients(active.blocked_clients);
        self.presentation.timer_update = ResizeTransactionTimerUpdate::Cancel;

        if self.presentation.queued {
            self.resume_queued_resize_transaction();
        } else {
            self.finish_resize_transactions();
            self.flush_deferred_x11_configures();
        }
    }

    fn log_resize_transaction_timeout(&self, active: &ProtocolTransition) {
        // A timeout means the user saw a degraded transition. The summary has
        // to survive the default session filter; the per-participant detail
        // below stays at debug.
        info!(
            generation = active.generation,
            waiting = active.waiting_len(),
            "resize transaction timed out"
        );
        for participant in &active.waiting {
            let view = self
                .views
                .iter()
                .find(|view| view.id() == participant.view_id);
            let target = active
                .targets
                .iter()
                .find(|(view_id, _)| *view_id == participant.view_id)
                .map(|(_, target)| target);
            let evidence = view.and_then(|view| view.pending_commit_evidence());
            let next_commit_ready = evidence.is_some_and(|evidence| participant.is_ready(evidence));
            debug!(
                generation = active.generation,
                view = ?participant.view_id,
                protocol = view.map(|view| view.kind().label()).unwrap_or("missing"),
                required = ?participant.fence,
                next_commit_evidence = ?evidence,
                next_commit_ready,
                committed_size = ?view.and_then(|view| view.committed_size()),
                target_outer = ?target.map(|target| target.outer),
                target_content = ?target.map(|target| target.content),
                target_output = ?target.map(|target| target.output_name.as_str()),
                presented = ?self
                    .presentation
                    .presented
                    .view(participant.view_id)
                    .map(scene::PresentedView::target),
                presented_output = ?self
                    .presentation
                    .presented
                    .view(participant.view_id)
                    .map(scene::PresentedView::output_name),
                logical_output = ?self.desktop.output_name_for_view(participant.view_id),
                "resize transaction participant remained unready"
            );
        }
    }

    fn clear_presented_targets(&mut self) {
        // A minimized view keeps its geometry as a later restore source; see
        // `PresentedScene::release_held`.
        let minimized = self
            .views
            .iter()
            .map(|view| view.id())
            .filter(|id| self.desktop.is_minimized(*id))
            .collect::<Vec<_>>();
        self.presentation
            .presented
            .release_held(|view_id| minimized.contains(&view_id));
    }
}

pub(super) fn rebind_barrier(barrier: &mut Option<Barrier>, from: &Barrier, to: &Barrier) -> bool {
    if barrier.as_ref() != Some(from) {
        return false;
    }
    *barrier = Some(to.clone());
    true
}

fn select_presented_target(
    move_overlay: Option<(LayoutRect, LayoutRect)>,
    held: Option<(LayoutRect, LayoutRect)>,
    logical: Option<(LayoutRect, LayoutRect)>,
) -> Option<(LayoutRect, LayoutRect)> {
    move_overlay.or(held).or(logical)
}

fn move_overlay_order(
    order: impl Iterator<Item = ViewId>,
    overlay: Option<ViewId>,
) -> impl Iterator<Item = ViewId> {
    overlay
        .into_iter()
        .chain(order.filter(move |id| Some(*id) != overlay))
}

fn same_presentation_membership(source: &[ViewId], target: &[ViewId]) -> bool {
    source.len() == target.len()
        && source.iter().all(|id| target.contains(id))
        && target.iter().all(|id| source.contains(id))
}

fn presentation_membership_changed(presented: Option<&[ViewId]>, ready: &[ViewId]) -> bool {
    presented.is_some_and(|presented| !same_presentation_membership(presented, ready))
}

/// True when a membership change is occlusion rather than topology.
///
/// The hazard the topology bit exists to prevent is a member with no coherent
/// source or target, and both halves of that are already answered per member
/// before admission reads the bit: `participates_in_relayout` drops a
/// candidate absent from the source order, and `ineligible_member` drops one
/// the desktop reports as not visible. What survives is the intersection -
/// present in the source, visible in the target - and every member of it has a
/// real source and a real target. The round-level bit was then refusing that
/// safe set because of members it had already removed.
///
/// So ask what the difference between the two memberships actually is. When
/// every view entering or leaving the presentation is still mapped on a
/// workspace an output shows, nothing opened, closed, minimized or changed
/// workspace: a layout has merely changed how many of the views it holds it
/// presents, which is what monocle and deck do on every entry, exit and
/// promotion of their top. Anything else keeps the conservative fallback.
///
/// Written about that property rather than about monocle and deck, because the
/// next layout to present a subset of what it holds lands here too and a rule
/// naming layout kinds would not carry it.
///
/// An empty difference answers false. Membership is compared as a set, so the
/// bit is never set without one, and claiming an exemption for a change that
/// did not happen would be a second way to reach `Stable`.
fn occluded_membership_change(
    desktop: &crate::desktop::DesktopState,
    source: &[ViewId],
    target: &[ViewId],
) -> bool {
    let mut entering_or_leaving = source
        .iter()
        .filter(|id| !target.contains(id))
        .chain(target.iter().filter(|id| !source.contains(id)))
        .copied()
        .peekable();
    entering_or_leaving.peek().is_some()
        && entering_or_leaving.all(|id| desktop.is_mapped_on_visible_workspace(id))
}

/// Every view this round stops presenting while it stays on the desktop.
///
/// The removed half of [`occluded_membership_change`], asked one level down:
/// that predicate decides whether the round may animate at all, and this one
/// decides what has to be drawn underneath it while it does. Both read
/// `DesktopState::is_mapped_on_visible_workspace`, so a view that is closing,
/// minimizing or leaving for a hidden workspace is excluded here exactly as it
/// is excluded there - each of those owns a transition of its own, and
/// retaining a second picture of it would draw it twice.
///
/// A view with a slot of its own to travel to is admitted as an ordinary
/// member instead and drawn by its own motion; `begin_ready_relayout` drops it
/// from what this returns, for the same reason. Retention is what answers for
/// a view that has stopped being presented and is *not* moving.
///
/// Captured where the round is admitted, because `presented` still describes
/// where each view was drawn and stops doing so at the handoff; see
/// [`RetainedBackground`].
fn occluded_retention(
    desktop: &crate::desktop::DesktopState,
    source: &[ViewId],
    target: &[ViewId],
    presented: impl Fn(ViewId) -> Option<(LayoutRect, LayoutRect)>,
) -> Vec<RetainedBackground> {
    source
        .iter()
        .copied()
        .filter(|id| !target.contains(id) && desktop.is_mapped_on_visible_workspace(*id))
        .filter_map(|view_id| {
            let (outer, content) = presented(view_id)?;
            Some(RetainedBackground {
                view_id,
                outer,
                content,
            })
        })
        .collect()
}

/// A detached close snapshot makes a removal-only membership change safe for
/// survivor relayout. Any added or otherwise uncovered member keeps the
/// conservative topology fallback.
fn covered_topology_removal(source: &[ViewId], target: &[ViewId], detached: &[ViewId]) -> bool {
    if same_presentation_membership(source, target) || target.iter().any(|id| !source.contains(id))
    {
        return false;
    }
    let removed = source
        .iter()
        .copied()
        .filter(|id| !target.contains(id))
        .collect::<Vec<_>>();
    !removed.is_empty() && removed.iter().all(|id| detached.contains(id))
}

fn covered_detached_topology_removal(
    source: &[ViewId],
    target: &[ViewId],
    detached_closing: &[ViewId],
    detached_minimizing: &[ViewId],
) -> bool {
    let detached = detached_closing
        .iter()
        .chain(detached_minimizing)
        .copied()
        .collect::<Vec<_>>();
    let ready_target = target
        .iter()
        .copied()
        .filter(|id| !detached.contains(id))
        .collect::<Vec<_>>();
    covered_topology_removal(source, &ready_target, &detached)
}

/// The views whose protocol fullscreen state differs between the presented
/// source and this round's target.
///
/// `window_resize` crops one complete client frame into an interpolated
/// rectangle, which is honest only while the source and target frames are the
/// same picture at two sizes - a terminal showing more of itself, a tiled
/// window taking a neighbour's space. `xdg_toplevel` fullscreen is precisely
/// the signal by which a client *recomposes* its content instead: chrome and
/// toolbars go away and one element is presented alone. The two frames are
/// then different pictures, and interpolating between them draws a fragment of
/// the new composition growing out of the old slot - a browser video reads as
/// the whole window resizing first and the video arriving afterwards.
///
/// Maximize deliberately is not this. A maximized client keeps its
/// composition, so it is an ordinary resize and keeps animating.
fn recomposing_views(source: &[PresentedCover], target: &[PresentedCover]) -> Vec<ViewId> {
    let fullscreen =
        |covers: &[PresentedCover]| PresentedCover::views_of(covers, CoverKind::Fullscreen);
    let (entered, left) = (fullscreen(target), fullscreen(source));
    entered
        .iter()
        .copied()
        .filter(|view| !left.contains(view))
        .chain(left.iter().copied().filter(|view| !entered.contains(view)))
        .collect()
}

/// The views covering their whole workspace, of either kind that grows.
///
/// Maximized and layout covers want the same transition: both put one window
/// over siblings that stay mapped on the same workspace, and both look right
/// only when those siblings are retained underneath while the cover grows.
/// Asking one question of both is what let monocle reuse a path that was
/// already proven rather than grow a second one beside it.
///
/// Fullscreen is deliberately absent. It is the protocol signal by which a
/// client recomposes its content, so its geometry does not animate at all and
/// there is nothing for a background to sit under.
fn workspace_cover_views(covers: &[PresentedCover]) -> Vec<ViewId> {
    PresentedCover::views_of(covers, CoverKind::Maximized)
        .into_iter()
        .chain(PresentedCover::views_of(covers, CoverKind::Layout))
        .collect()
}

fn workspace_cover_retention(
    source: &[ViewId],
    target: &[ViewId],
    source_cover: &[ViewId],
    target_cover: &[ViewId],
    same_workspace: impl Fn(ViewId, ViewId) -> bool,
    eligible: impl Fn(ViewId) -> bool,
    presented: impl Fn(ViewId) -> Option<(LayoutRect, LayoutRect)>,
) -> Option<Vec<RetainedBackground>> {
    let entered = target_cover
        .iter()
        .copied()
        .filter(|id| !source_cover.contains(id))
        .collect::<Vec<_>>();
    let exited = source_cover
        .iter()
        .copied()
        .filter(|id| !target_cover.contains(id))
        .collect::<Vec<_>>();
    let (view_id, entering) = match (entered.as_slice(), exited.as_slice()) {
        ([view_id], []) => (*view_id, true),
        ([], [view_id]) => (*view_id, false),
        _ => return None,
    };
    if !source.contains(&view_id) || !target.contains(&view_id) {
        return None;
    }
    let removed = source
        .iter()
        .copied()
        .filter(|id| !target.contains(id))
        .collect::<Vec<_>>();
    let added = target
        .iter()
        .copied()
        .filter(|id| !source.contains(id))
        .collect::<Vec<_>>();
    let changed = if entering {
        if !added.is_empty() || removed.is_empty() {
            return None;
        }
        &removed
    } else {
        if !removed.is_empty() || added.is_empty() {
            return None;
        }
        &added
    };
    (eligible(view_id)
        && changed
            .iter()
            .all(|id| eligible(*id) && same_workspace(view_id, *id)))
    .then(|| {
        // Captured here, where the presented sample still describes where each
        // of these views was drawn: this runs before the handoff advances that
        // sample to the target. A view whose rectangle cannot be answered is
        // left out rather than guessed at, which retains nothing for it and is
        // the behaviour from before backgrounds were retained at all.
        //
        // An exiting cover retains nothing: what it uncovers is entering the
        // presentation, not leaving it. `Some` still separates that from a
        // round this is not a cover transition for at all, which is what keeps
        // the branch ahead of the occlusion predicate.
        if entering {
            removed
                .iter()
                .filter_map(|id| {
                    let (outer, content) = presented(*id)?;
                    Some(RetainedBackground {
                        view_id: *id,
                        outer,
                        content,
                    })
                })
                .collect()
        } else {
            Vec::new()
        }
    })
}

/// True when a superseded round must abandon its handoff entirely.
///
/// Only an unready round qualifies. Its participants never satisfied the fence,
/// so it holds no buffers that could be presented and nothing it produced may
/// reach the renderer. A *ready* superseded round is the opposite case: its
/// clients have committed, and skipping it threw that frame away, jumped the
/// hold to its target and left the successor to travel from a rectangle the
/// user never saw. Sustained keyboard input reaches this every time a request
/// lands inside the previous round's fence, which is why rapid movement kept
/// snapping. It hands off like any other round instead, and the successor
/// captures the motion that starts here.
///
/// Direct manipulation is excluded because every ready intermediate target must
/// become visible so a grab keeps tracking physical input.
fn should_skip_superseded_completion(queued: bool, direct_manipulation: bool, ready: bool) -> bool {
    queued && !direct_manipulation && !ready
}

fn interactive_resize_completion(grab_active: bool, pending_chain: bool) -> bool {
    grab_active || pending_chain
}

fn direct_manipulation_completion(interactive_resize: bool, move_overlay: bool) -> bool {
    interactive_resize || move_overlay
}

fn should_begin_relayout(workspace_animation: bool, interactive_resize: bool) -> bool {
    !workspace_animation && !interactive_resize
}

fn participates_in_relayout(source_order: &[ViewId], candidate: ViewId) -> bool {
    source_order.contains(&candidate)
}

fn held_transaction_chain_is_idle(queued: bool, direct_manipulation_active: bool) -> bool {
    !queued && !direct_manipulation_active
}

/// Size the next configure would carry for one participant. X11 roots are
/// configured with a rectangle covering both the held and target geometry, so
/// they cannot be compared against the target content size directly.
fn protocol_target_size(
    is_x11: bool,
    presented_content: LayoutRect,
    target: LayoutRect,
) -> (i32, i32) {
    if is_x11 {
        x11_covering_target(presented_content, target).size
    } else {
        target.size
    }
}

fn x11_covering_target(held: LayoutRect, target: LayoutRect) -> LayoutRect {
    LayoutRect::new(
        target.location,
        (
            held.size.0.max(target.size.0),
            held.size.1.max(target.size.1),
        ),
    )
}

fn has_pending_buffer_removal(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        matches!(
            attributes.pending().buffer.as_ref(),
            Some(BufferAssignment::Removed)
        )
    })
}

#[cfg(test)]
mod tests {
    use smithay::wayland::compositor::Barrier;

    use super::scene;
    use super::{
        CoverKind, PresentedCover, ProtocolTransition, RetainedBackground, SpecialPresentation,
        Transition, covered_detached_topology_removal, covered_topology_removal,
        direct_manipulation_completion, held_transaction_chain_is_idle,
        interactive_resize_completion, move_overlay_order, participates_in_relayout,
        presentation_membership_changed, rebind_barrier, same_presentation_membership,
        select_presented_target, should_begin_relayout, should_skip_superseded_completion,
        workspace_cover_retention, x11_covering_target,
    };
    use crate::desktop::{DesktopState, ViewId};
    use crate::layout::LayoutRect;
    use crate::shell::{LayoutRepositionPolicy, ShellState};

    #[test]
    fn held_special_overlay_remains_display_only_after_logical_hide() {
        let mut shell = ShellState::default();
        shell.presentation.presented.hold(
            Vec::new(),
            None,
            Vec::new(),
            Vec::new(),
            Some(SpecialPresentation {
                output_name: "held".to_owned(),
                bounds: LayoutRect::new((10, 20), (800, 600)),
            }),
        );
        assert_eq!(
            shell.presented_special_output(),
            Some(("held", LayoutRect::new((10, 20), (800, 600))))
        );
        assert!(!shell.special_workspace_presented_at((10.0, 20.0).into()));
        assert!(!shell.special_workspace_presented_at((809.9, 619.9).into()));
        assert!(!shell.special_workspace_presented_at((810.0, 620.0).into()));
        assert!(!shell.special_workspace_presented_at((900.0, 100.0).into()));

        // A held sample with no overlay: the special workspace was hidden
        // while the sample still describes the visible desktop.
        shell
            .presentation
            .presented
            .hold(Vec::new(), None, Vec::new(), Vec::new(), None);
        assert_eq!(shell.presented_special_output(), None);
        assert!(!shell.special_workspace_presented_at((100.0, 100.0).into()));
    }

    #[test]
    fn active_move_is_above_windows_from_earlier_output_groups() {
        let mut desktop = DesktopState::default();
        let Some(destination) = desktop.create_view(false) else {
            return;
        };
        let Some(source_sibling) = desktop.create_view(false) else {
            return;
        };
        let Some(dragged) = desktop.create_view(false) else {
            return;
        };
        let grouped_order = [destination, source_sibling, dragged];

        assert_eq!(
            move_overlay_order(grouped_order.into_iter(), Some(dragged)).collect::<Vec<_>>(),
            vec![dragged, destination, source_sibling]
        );
    }

    #[test]
    fn active_move_geometry_is_not_masked_by_a_held_transaction() {
        let moving = (
            LayoutRect::new((340, 180), (420, 260)),
            LayoutRect::new((344, 184), (412, 252)),
        );
        let held = (
            LayoutRect::new((500, 300), (420, 260)),
            LayoutRect::new((504, 304), (412, 252)),
        );
        let logical = (
            LayoutRect::new((0, 0), (420, 260)),
            LayoutRect::new((4, 4), (412, 252)),
        );

        assert_eq!(
            select_presented_target(Some(moving), Some(held), Some(logical)),
            Some(moving)
        );
        assert_eq!(
            select_presented_target(None, Some(held), Some(logical)),
            Some(held)
        );
    }

    #[test]
    fn topology_change_is_not_an_isolated_window_resize() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::new(
            crate::desktop::OutputIdentity::new("test", "test", "test", "test"),
            "test".to_owned(),
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        let Some(first) = desktop.create_view(false) else {
            return;
        };
        let Some(second) = desktop.create_view(false) else {
            return;
        };

        assert!(same_presentation_membership(
            &[first, second],
            &[second, first]
        ));
        assert!(!same_presentation_membership(&[first], &[first, second]));
        assert!(!same_presentation_membership(&[first, second], &[first]));

        assert!(desktop.map_view(first));
        assert!(desktop.map_view(second));
        let presented = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        assert!(desktop.begin_close_reflow(second));
        let retained_render_order = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        assert!(same_presentation_membership(
            &presented,
            &retained_render_order
        ));
        let ready_membership = retained_render_order
            .into_iter()
            .filter(|id| !desktop.is_closing(*id))
            .collect::<Vec<_>>();
        assert!(!same_presentation_membership(&presented, &ready_membership));
    }

    #[test]
    fn only_snapshot_covered_removals_admit_topology_relayout() {
        let first = ViewId::for_test(1);
        let second = ViewId::for_test(2);
        let third = ViewId::for_test(3);
        let newcomer = ViewId::for_test(4);

        assert!(covered_topology_removal(
            &[first, second, third],
            &[first, third],
            &[second],
        ));
        assert!(covered_topology_removal(
            &[first, second, third],
            &[first],
            &[second, third],
        ));
        assert!(!covered_topology_removal(
            &[first, second, third],
            &[first, third],
            &[],
        ));
        assert!(!covered_topology_removal(
            &[first, second, third],
            &[first, third, newcomer],
            &[second],
        ));
        assert!(!covered_topology_removal(
            &[first, second, third],
            &[third, second, first],
            &[],
        ));

        assert!(covered_detached_topology_removal(
            &[first, second, third],
            &[first, third],
            &[],
            &[second],
        ));
        assert!(covered_detached_topology_removal(
            &[first, second, third],
            &[first, third],
            &[second],
            &[],
        ));
        assert!(!covered_detached_topology_removal(
            &[first, second, third],
            &[first, third],
            &[],
            &[],
        ));
    }

    /// The rule is about the fullscreen state alone. Reading it as "covering"
    /// would silently take the resize animation away from maximize, whose
    /// client keeps its composition and is an ordinary resize.
    #[test]
    fn only_a_fullscreen_state_change_recomposes_a_client() {
        let entering = ViewId::for_test(1);
        let leaving = ViewId::for_test(2);
        let staying = ViewId::for_test(3);
        let maximizing = ViewId::for_test(4);
        let cover = |view, kind| PresentedCover { view, kind };
        let source = [
            cover(leaving, CoverKind::Fullscreen),
            cover(staying, CoverKind::Fullscreen),
        ];
        let target = [
            cover(entering, CoverKind::Fullscreen),
            cover(staying, CoverKind::Fullscreen),
            cover(maximizing, CoverKind::Maximized),
        ];
        let recomposing = super::recomposing_views(&source, &target);
        assert!(recomposing.contains(&entering));
        assert!(recomposing.contains(&leaving));
        assert!(!recomposing.contains(&staying));
        assert!(!recomposing.contains(&maximizing));
        assert_eq!(recomposing.len(), 2);
        // A maximized window going fullscreen recomposes in both directions,
        // even though it covered its workspace the whole time.
        let maximized = [cover(entering, CoverKind::Maximized)];
        let fullscreen = [cover(entering, CoverKind::Fullscreen)];
        assert_eq!(
            super::recomposing_views(&maximized, &fullscreen),
            vec![entering]
        );
        assert_eq!(
            super::recomposing_views(&fullscreen, &maximized),
            vec![entering]
        );
        assert!(super::recomposing_views(&maximized, &maximized).is_empty());
    }

    /// Every view has the same rectangle here; the classification under test
    /// is about membership, and the geometry only has to be answerable.
    fn test_rect() -> LayoutRect {
        LayoutRect::new((0, 0), (100, 100))
    }

    fn test_presented(_: ViewId) -> Option<(LayoutRect, LayoutRect)> {
        Some((test_rect(), test_rect()))
    }

    #[test]
    fn workspace_cover_classification_is_exact_and_directional() {
        let cover = ViewId::for_test(1);
        let sibling = ViewId::for_test(2);
        let other_output = ViewId::for_test(3);
        let same_workspace = |first: ViewId, second: ViewId| {
            ((first == cover || first == sibling) && (second == cover || second == sibling))
                || (first == other_output && second == other_output)
        };

        let entering = workspace_cover_retention(
            &[cover, sibling, other_output],
            &[cover, other_output],
            &[],
            &[cover],
            same_workspace,
            |_| true,
            test_presented,
        )
        .expect("covered maximize entry");
        assert_eq!(
            entering,
            [RetainedBackground {
                view_id: sibling,
                outer: test_rect(),
                content: test_rect(),
            }]
        );

        let exiting = workspace_cover_retention(
            &[cover, other_output],
            &[cover, sibling, other_output],
            &[cover],
            &[],
            same_workspace,
            |_| true,
            test_presented,
        )
        .expect("prepared maximize exit");
        // Directional: what an exiting cover uncovers is entering the
        // presentation, so there is nothing to retain underneath it.
        assert!(exiting.is_empty());

        assert!(
            workspace_cover_retention(
                &[cover, sibling],
                &[cover, other_output],
                &[],
                &[cover],
                same_workspace,
                |_| true,
                test_presented,
            )
            .is_none()
        );
        assert!(
            workspace_cover_retention(
                &[cover, sibling],
                &[cover],
                &[],
                &[],
                same_workspace,
                |_| true,
                test_presented,
            )
            .is_none()
        );
        assert!(
            workspace_cover_retention(
                &[cover, sibling],
                &[cover],
                &[],
                &[cover],
                same_workspace,
                |id| id != sibling,
                test_presented,
            )
            .is_none()
        );
    }

    #[test]
    fn tiled_maximize_membership_forms_a_reversible_cover_transition() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::new(
            crate::desktop::OutputIdentity::new("test", "test", "test", "test"),
            "test".to_owned(),
            LayoutRect::new((0, 0), (1200, 800)),
        )]);
        let first = desktop.create_view(false).expect("first view");
        let maximized = desktop.create_view(false).expect("maximized view");
        let third = desktop.create_view(false).expect("third view");
        assert!(desktop.map_view(first));
        assert!(desktop.map_view(maximized));
        assert!(desktop.map_view(third));
        assert!(desktop.focus(maximized));

        let tiled_order = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        assert!(desktop.set_maximized(maximized, true));
        let cover_order = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        let entering = workspace_cover_retention(
            &tiled_order,
            &cover_order,
            &[],
            &[maximized],
            |left, right| desktop.workspace_for_view(left) == desktop.workspace_for_view(right),
            |id| desktop.is_mapped(id) && !desktop.is_closing(id),
            test_presented,
        )
        .expect("maximize entry");
        assert_eq!(entering.len(), 2);

        assert!(desktop.set_maximized(maximized, false));
        let restored_order = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        let exiting = workspace_cover_retention(
            &cover_order,
            &restored_order,
            &[maximized],
            &[],
            |left, right| desktop.workspace_for_view(left) == desktop.workspace_for_view(right),
            |id| desktop.is_mapped(id) && !desktop.is_closing(id),
            test_presented,
        )
        .expect("maximize exit");
        assert!(exiting.is_empty());
    }

    #[test]
    fn occlusion_is_retained_and_departure_is_not() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::new(
            crate::desktop::OutputIdentity::new("test", "test", "test", "test"),
            "test".to_owned(),
            LayoutRect::new((0, 0), (1200, 800)),
        )]);
        let first = desktop.create_view(false).expect("first view");
        let second = desktop.create_view(false).expect("second view");
        let top = desktop.create_view(false).expect("third view");
        for id in [first, second, top] {
            assert!(desktop.map_view(id));
        }
        // Mapping last leaves `top` focused, which is the tiled view monocle
        // then presents alone
        let tiled = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        assert!(desktop.set_layout(sweets_config::LayoutKind::Monocle));
        let occluded = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        assert_eq!(occluded, [top]);

        let retained = super::occluded_retention(&desktop, &tiled, &occluded, test_presented);
        let mut retained_ids = retained
            .iter()
            .map(|retained| retained.view_id)
            .collect::<Vec<_>>();
        retained_ids.sort_by_key(|id| id.number());
        assert_eq!(retained_ids, [first, second]);

        // Minimizing is one of the ways a view leaves the desktop rather than
        // being covered, and it owns a transition of its own
        assert!(desktop.set_minimized(second, true));
        let retained = super::occluded_retention(&desktop, &tiled, &occluded, test_presented);
        assert_eq!(
            retained.iter().map(|r| r.view_id).collect::<Vec<_>>(),
            [first]
        );

        // A rectangle that cannot be answered is left out rather than guessed
        // at, exactly as the cover path leaves it out
        assert!(super::occluded_retention(&desktop, &tiled, &occluded, |_| None).is_empty());
    }

    #[test]
    fn forgetting_detached_close_member_recomputes_survivor_membership() {
        let first = ViewId::for_test(1);
        let closing = ViewId::for_test(2);
        let newcomer = ViewId::for_test(3);

        assert!(presentation_membership_changed(
            Some(&[first, closing]),
            &[first],
        ));
        assert!(!presentation_membership_changed(Some(&[first]), &[first],));
        assert!(presentation_membership_changed(
            Some(&[first]),
            &[first, newcomer],
        ));
    }

    #[test]
    fn x11_mixed_axis_resize_covers_held_and_target_presentations() {
        let held = LayoutRect::new((100, 50), (800, 700));
        let target = LayoutRect::new((200, 80), (1_000, 500));

        assert_eq!(
            x11_covering_target(held, target),
            LayoutRect::new((200, 80), (1_000, 700))
        );
        assert_eq!(
            x11_covering_target(target, held),
            LayoutRect::new((100, 50), (1_000, 700))
        );
    }

    #[test]
    fn popup_reconfiguration_waits_for_an_active_transaction() {
        let mut shell = ShellState::default();
        assert!(shell.reconfigure_popups_if_transaction_idle());

        shell.presentation.active = Some(Transition::Protocol(ProtocolTransition {
            generation: 1,
            barrier: Barrier::new(false),
            topology_changed: false,
            targets: Vec::new(),
            target: scene::TargetMembership::default(),
            waiting: Vec::new(),
            applying: Vec::new(),
            staged: false,
            blocked_clients: Default::default(),
            layout_reposition: LayoutRepositionPolicy::Disabled,
        }));

        assert!(!shell.reconfigure_popups_if_transaction_idle());
    }

    #[test]
    fn superseded_owner_rebinds_directly_to_the_latest_barrier() {
        let first = Barrier::new(false);
        let latest = Barrier::new(false);
        let unrelated = Barrier::new(false);
        let mut owner = Some(first.clone());

        assert!(!rebind_barrier(&mut owner, &unrelated, &latest));
        assert_eq!(owner.as_ref(), Some(&first));
        assert!(rebind_barrier(&mut owner, &first, &latest));
        assert_eq!(owner.as_ref(), Some(&latest));

        first.signal();
        assert!(first.is_signaled());
        assert!(!latest.is_signaled());
    }

    #[test]
    fn direct_manipulation_publishes_queued_intermediate_targets() {
        assert!(should_skip_superseded_completion(true, false, false));
        assert!(!should_skip_superseded_completion(true, true, false));
        assert!(!should_skip_superseded_completion(false, true, false));
    }

    /// A ready superseded round hands off like any other.
    ///
    /// Its clients have committed, so the frame exists; discarding it jumped
    /// the hold to a target the user never saw and left the successor
    /// travelling from that rectangle. Sustained keyboard movement lands a
    /// request inside the previous round's fence constantly, which is the one
    /// window a capture cannot run in, so this was reached on ordinary input.
    #[test]
    fn a_ready_superseded_round_still_reaches_its_handoff() {
        assert!(!should_skip_superseded_completion(true, false, true));
        assert!(should_skip_superseded_completion(true, false, false));
    }

    #[test]
    fn pointer_release_keeps_the_final_completion_direct() {
        assert!(interactive_resize_completion(true, false));
        assert!(interactive_resize_completion(false, true));
        assert!(!interactive_resize_completion(false, false));
        assert!(!held_transaction_chain_is_idle(true, false));
        assert!(held_transaction_chain_is_idle(false, false));
    }

    #[test]
    fn tiled_move_keeps_sibling_relayout_eligible() {
        assert!(direct_manipulation_completion(false, true));
        assert!(should_begin_relayout(false, false));
        assert!(!should_begin_relayout(false, true));
    }

    #[test]
    fn coalesced_opening_relayout_contains_only_previously_displayed_windows() {
        let mut desktop = DesktopState::default();
        let existing = desktop.create_view(false).expect("existing view");
        let newcomer = desktop.create_view(false).expect("new view");
        let source_order = [existing];

        assert!(participates_in_relayout(&source_order, existing));
        assert!(!participates_in_relayout(&source_order, newcomer));
    }
}
