use std::time::Duration;

use smithay::{
    desktop::PopupManager,
    reexports::wayland_server::{Client, Resource, protocol::wl_surface::WlSurface},
    utils::Rectangle,
    wayland::compositor::{Barrier, BufferAssignment, SurfaceAttributes, with_states},
};
use tracing::{debug, trace};

use crate::{
    animation::{
        AnimationFamily, AnimationInteraction, AnimationOwnership, AnimationTarget,
        AnimationTransitionDescriptor, GeometryPoint, GeometryRect, GeometrySize, TransitionOutput,
    },
    desktop::ViewId,
    layout::LayoutRect,
};

use super::{SceneSurface, ShellState, SurfaceDamagePolicy};

mod readiness;
mod state;

use readiness::{ConfigureParticipant, entering_requires_resend, paces_presented_output};
pub(super) use state::ResizeTransactions;
use state::{
    ActiveResizeTransaction, HeldAnimationProjection, PresentedTarget, SpecialPresentation,
};
pub(crate) use state::{ResizeCommitAction, ResizeTransactionTimerUpdate};

const RESIZE_TRANSACTION_TIMEOUT: Duration = Duration::from_millis(300);
const MAX_MOVE_BLUR_SPREAD: i32 = 150;

#[derive(Debug)]
struct ViewGeometryHandoff {
    view_id: ViewId,
    source_outer: LayoutRect,
    source_content: LayoutRect,
    source_output: String,
    destination_outer: LayoutRect,
    destination_content: LayoutRect,
    destination_output: String,
    source_order: usize,
    destination_order: usize,
    source_special: bool,
    destination_special: bool,
    held_outputs: Vec<(String, crate::animation::AnimationProjection)>,
}

impl ViewGeometryHandoff {
    fn family(&self) -> Option<AnimationFamily> {
        let outer_delta = (
            i64::from(self.destination_outer.location.0) - i64::from(self.source_outer.location.0),
            i64::from(self.destination_outer.location.1) - i64::from(self.source_outer.location.1),
        );
        let content_delta = (
            i64::from(self.destination_content.location.0)
                - i64::from(self.source_content.location.0),
            i64::from(self.destination_content.location.1)
                - i64::from(self.source_content.location.1),
        );
        if self.source_special != self.destination_special
            || (self.source_outer == self.destination_outer
                && self.source_content == self.destination_content)
        {
            return None;
        }
        if self.source_outer.size == self.destination_outer.size
            && self.source_content.size == self.destination_content.size
            && outer_delta == content_delta
            && outer_delta != (0, 0)
        {
            Some(AnimationFamily::Move)
        } else {
            Some(AnimationFamily::Resize)
        }
    }
}

impl ShellState {
    pub(crate) fn presentation_transaction_is_active(&self) -> bool {
        self.resize_transactions.is_active()
    }

    pub(super) fn reconfigure_popups_if_transaction_idle(&mut self) -> bool {
        if self.resize_transactions.is_active() {
            return false;
        }
        self.reconfigure_popups_for_output();
        true
    }

    pub(super) fn capture_resize_presentation(&mut self) {
        if self.resize_transactions.is_active() {
            return;
        }
        self.resize_transactions.animation_holds.clear();
        for view in &self.views {
            let view_id = view.id();
            let outputs = self
                .animations
                .submitted_projections(AnimationTarget::View(view_id));
            if !outputs.is_empty() {
                self.resize_transactions
                    .animation_holds
                    .push(HeldAnimationProjection { view_id, outputs });
            }
        }
        self.resize_transactions.presented_order =
            Some(self.desktop.stacking_top_to_bottom().collect::<Vec<_>>());
        self.resize_transactions.presented_focus = Some(self.desktop.focused());
        self.resize_transactions.presented_special = Some(
            self.desktop
                .stacking_top_to_bottom()
                .filter(|id| self.desktop.special_workspace_contains(*id))
                .collect(),
        );
        self.resize_transactions.presented_special_overlay =
            Some(self.current_special_presentation());
        let targets = self
            .views
            .iter()
            .filter_map(|view| {
                let id = view.id();
                let outer = self.desktop.target(id)?;
                Some((
                    id,
                    outer,
                    self.desktop.content_target(id)?,
                    self.desktop.output_name_for_view(id)?.to_owned(),
                    self.current_presented_appearance(id, outer)?,
                ))
            })
            .collect::<Vec<_>>();
        for (id, outer, content, output_name, appearance) in targets {
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.set_presented_target(outer, content, output_name, appearance);
            }
        }
    }

    pub(super) fn stage_resize_transaction(&mut self) {
        if self.resize_transactions.is_active() {
            self.resize_transactions.queue_latest();
            return;
        }
        self.begin_resize_transaction();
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
        if !self.desktop.is_visible(view_id)
            || !self
                .presentation_order()
                .any(|candidate| candidate == view_id)
        {
            return None;
        }
        self.capture_resize_presentation();
        let output_name = self.presented_output_name(view_id).map(str::to_owned)?;
        let held_focus = self
            .presented_focus()
            .unwrap_or_else(|| self.desktop.focused())
            == Some(view_id);
        let urgent = self.desktop.is_urgent(view_id);
        let (opacity, effects) = self.capture_closing_visuals(view_id, &output_name)?;

        if !self.desktop.begin_close_reflow(view_id) {
            self.finish_resize_transactions();
            return None;
        }

        let client = block_commit.then(|| surface.client()).flatten();
        let barrier = if self.resize_transactions.is_active() {
            self.resize_transactions.queue_latest_with_blocker(client)
        } else {
            self.begin_resize_transaction();
            let active = self.resize_transactions.active.as_mut()?;
            if let Some(client) = client {
                active.blocked_clients.record(client);
            }
            active.barrier.clone()
        };
        if barrier.is_signaled() {
            trace!(
                ?view_id,
                "close presentation completed without an asynchronous hold"
            );
            return None;
        }
        self.closing_presentations.push(super::ClosingPresentation {
            view_id,
            output_name,
            barrier: barrier.clone(),
            held_focus,
            urgent,
            opacity,
            effects,
        });
        trace!(
            ?view_id,
            "holding closing presentation for workspace reflow"
        );
        Some(barrier)
    }

    fn capture_closing_visuals(
        &mut self,
        view_id: ViewId,
        output_name: &str,
    ) -> Option<(f32, Vec<super::SceneBlur>)> {
        let (_, content) = self.presented_target(view_id)?;
        let index = self.views.iter().position(|view| view.id() == view_id)?;
        let appearance = self.presented_appearance(&self.views[index]);
        let root_scene = SceneSurface {
            surface: self.views[index].root_surface().clone(),
            location: self.views[index].surface_location(content),
            clip: Some(Rectangle::new(content.location.into(), content.size.into())),
            visibility: None,
            output_name: output_name.to_owned(),
            snapshot_owner: Some(view_id),
            damage_policy: if self.views[index].is_x11() {
                SurfaceDamagePolicy::FullOnFractionalScale
            } else {
                SurfaceDamagePolicy::Tracked
            },
            rounding: self.scene_rounding(appearance.corner_radius(), content),
            opacity: appearance.opacity(),
            protocol_blur: self.protocol_blur_for_appearance(appearance),
            optimized_blur_source: false,
            special: self.presented_is_special(view_id),
        };
        let mut effects = root_scene.retained_protocol_blurs();
        if effects.is_empty()
            && let Some(effect) = self.scene_blur_for_view(index, content, appearance, output_name)
        {
            effects.push(effect);
        }
        Some((appearance.opacity(), effects))
    }

    pub(super) fn finish_resize_transactions(&mut self) {
        if self.resize_transactions.is_active() {
            return;
        }
        if self.resize_transactions.deferred_configure {
            self.resize_transactions.deferred_configure = false;
            self.sync_toplevel_configures_now();
        }
        if self.tiled_resize.is_none() && self.floating_resize.is_none() {
            self.clear_presented_targets();
        }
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
        let generation = {
            let Some(active) = self.resize_transactions.active.as_mut() else {
                return ResizeCommitAction::None;
            };
            let Some(index) = active.waiting.iter().position(|participant| {
                participant.view_id == view_id && participant.is_ready(evidence)
            }) else {
                trace!(
                    ?view_id,
                    ?evidence,
                    "resize transaction commit does not cover its target yet"
                );
                return ResizeCommitAction::None;
            };

            let participant = active.waiting.remove(index);
            trace!(
                ?view_id,
                required = ?participant.fence,
                committed = ?evidence,
                remaining = active.waiting.len(),
                generation = active.generation,
                "resize transaction participant is ready"
            );
            if !active.waiting.is_empty() {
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
            active.generation
        };
        self.complete_resize_transaction(generation, false);
        ResizeCommitAction::None
    }

    pub(crate) fn take_resize_transaction_timer_update(&mut self) -> ResizeTransactionTimerUpdate {
        self.resize_transactions.take_timer_update()
    }

    pub(crate) fn handle_resize_transaction_timeout(&mut self, generation: u64) {
        let current = self
            .resize_transactions
            .active
            .as_ref()
            .map(|active| active.generation);
        if current == Some(generation) {
            self.complete_resize_transaction(generation, true);
        }
    }

    pub(crate) fn take_released_resize_clients(&mut self) -> Vec<Client> {
        self.resize_transactions.take_released_clients()
    }

    pub(crate) fn resize_transaction_paces_surface_on_output(
        &self,
        surface: &WlSurface,
        output_name: &str,
    ) -> bool {
        let Some(active) = self.resize_transactions.active.as_ref() else {
            return false;
        };
        let Some(view) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
        else {
            return false;
        };
        paces_presented_output(
            active
                .waiting
                .iter()
                .any(|participant| participant.view_id == view.id()),
            view.presented_output_name(),
            output_name,
        )
    }

    pub(crate) fn resize_transaction_pacing_surfaces(&self, output_name: &str) -> Vec<WlSurface> {
        let Some(active) = self.resize_transactions.active.as_ref() else {
            return Vec::new();
        };
        active
            .waiting
            .iter()
            .filter_map(|participant| {
                let view = self
                    .views
                    .iter()
                    .find(|view| view.id() == participant.view_id)?;
                paces_presented_output(true, view.presented_output_name(), output_name)
                    .then(|| view.root_surface().clone())
            })
            .collect()
    }

    pub(crate) fn resize_transaction_paces_output(&self, output_name: &str) -> bool {
        let Some(active) = self.resize_transactions.active.as_ref() else {
            return false;
        };
        active.waiting.iter().any(|participant| {
            self.views
                .iter()
                .find(|view| view.id() == participant.view_id)
                .is_some_and(|view| {
                    paces_presented_output(true, view.presented_output_name(), output_name)
                })
        })
    }

    pub(super) fn forget_resize_view(&mut self, view_id: ViewId) {
        self.animations
            .settle_target(AnimationTarget::View(view_id));
        self.resize_transactions
            .animation_holds
            .retain(|hold| hold.view_id != view_id);
        let current_focus = self.desktop.focused();
        if let Some(order) = self.resize_transactions.presented_order.as_mut() {
            order.retain(|candidate| *candidate != view_id);
        }
        if self.resize_transactions.presented_focus == Some(Some(view_id)) {
            self.resize_transactions.presented_focus = Some(current_focus);
        }
        let Some(active) = self.resize_transactions.active.as_mut() else {
            return;
        };
        active
            .waiting
            .retain(|participant| participant.view_id != view_id);
        active.targets.retain(|(id, _)| *id != view_id);
        active.order.retain(|candidate| *candidate != view_id);
        active.special.retain(|candidate| *candidate != view_id);
        if active.focus == Some(view_id) {
            active.focus = current_focus;
        }
        if active.waiting.is_empty() {
            let generation = active.generation;
            self.complete_resize_transaction(generation, false);
        }
    }

    pub(super) fn presented_target(&self, view_id: ViewId) -> Option<(LayoutRect, LayoutRect)> {
        let view = self.views.iter().find(|view| view.id() == view_id)?;
        view.presented_target().or_else(|| {
            Some((
                self.desktop.target(view_id)?,
                self.desktop.content_target(view_id)?,
            ))
        })
    }

    pub(super) fn presented_output_name(&self, view_id: ViewId) -> Option<&str> {
        self.views
            .iter()
            .find(|view| view.id() == view_id)?
            .presented_output_name()
            .or_else(|| self.desktop.output_name_for_view(view_id))
    }

    pub(super) fn presentation_order(&self) -> impl Iterator<Item = ViewId> + '_ {
        let presented = self.resize_transactions.presented_order.as_deref();
        let order = presented.into_iter().flatten().copied().chain(
            self.desktop
                .stacking_top_to_bottom()
                .filter(move |_| presented.is_none()),
        );
        // A moving root can intersect a different output before ownership changes.
        // Its source output's discovery position must not decide destination stacking.
        move_overlay_order(order, self.desktop.move_overlay())
    }

    pub(super) fn presented_focus(&self) -> Option<Option<ViewId>> {
        self.resize_transactions.presented_focus
    }

    pub(super) fn presented_is_special(&self, view_id: ViewId) -> bool {
        self.resize_transactions
            .presented_special
            .as_ref()
            .map_or_else(
                || self.desktop.special_workspace_contains(view_id),
                |special| special.contains(&view_id),
            )
    }

    pub(super) fn presented_special_output(&self) -> Option<(&str, LayoutRect)> {
        if let Some(presented) = &self.resize_transactions.presented_special_overlay {
            return presented
                .as_ref()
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
        let queued_barrier = self.resize_transactions.queued_barrier.take();
        let queued_blocked_clients =
            std::mem::take(&mut self.resize_transactions.queued_blocked_clients);
        let presented_order = self.resize_transactions.presented_order.as_deref();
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
                let entering_presentation =
                    presented_order.is_some_and(|order| !order.contains(&id));
                let presented = view
                    .presented_target()
                    .or_else(|| entering_presentation.then_some((target.outer, target.content)))?;
                let presented_output = view
                    .presented_output_name()
                    .unwrap_or(target.output_name.as_str());
                let has_animation_hold = self.resize_transactions.animation_hold(id).is_some();
                (presented != (target.outer, target.content)
                    || presented_output != target.output_name
                    || entering_presentation
                    || has_animation_hold)
                    .then_some((id, target, presented, entering_presentation))
            })
            .collect::<Vec<_>>();
        if targets.is_empty() {
            self.resize_transactions.queued = false;
            if let Some(barrier) = queued_barrier {
                self.closing_presentations
                    .retain(|closing| closing.barrier != barrier);
                barrier.signal();
            }
            self.resize_transactions
                .release_clients(queued_blocked_clients);
            self.finish_resize_transactions();
            self.flush_deferred_x11_configures();
            return;
        }

        let held_views = self
            .resize_transactions
            .animation_holds
            .iter()
            .map(|hold| hold.view_id)
            .collect::<Vec<_>>();
        for view_id in held_views {
            self.animations
                .take_submitted_projections(AnimationTarget::View(view_id));
        }

        let mut waiting = Vec::new();
        for (view_id, target, presented, entering_presentation) in &targets {
            let size_changed = presented.1.size != target.content.size;
            let view = self.views.iter().find(|view| view.id() == *view_id);
            let committed_size = view.and_then(|view| view.committed_size());
            let x11_protocol_target = view
                .filter(|view| view.is_x11())
                .map(|_| x11_covering_target(presented.1, target.content));
            let required_size = x11_protocol_target
                .map(|target| target.size)
                .unwrap_or(target.content.size);
            let mut emission = self.sync_toplevel_configure_to_with_x11_target(
                *view_id,
                Some(target.content),
                x11_protocol_target,
            );
            if entering_requires_resend(*entering_presentation, target.content.size, committed_size)
                && emission.is_none()
            {
                emission = self
                    .views
                    .iter()
                    .find(|view| view.id() == *view_id)
                    .and_then(|view| view.resend_configure());
            }
            if let Some(emission) = emission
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

        let generation = self.resize_transactions.next_generation();
        let entering = targets
            .iter()
            .filter_map(|(view_id, _, _, entering)| entering.then_some(*view_id))
            .collect();
        let active = ActiveResizeTransaction {
            generation,
            barrier: queued_barrier.unwrap_or_else(|| Barrier::new(false)),
            targets: targets
                .into_iter()
                .map(|(view_id, target, _, _)| (view_id, target))
                .collect(),
            order: self.desktop.stacking_top_to_bottom().collect(),
            focus: self.desktop.focused(),
            special: self
                .desktop
                .stacking_top_to_bottom()
                .filter(|id| self.desktop.special_workspace_contains(*id))
                .collect(),
            special_overlay: self.current_special_presentation(),
            waiting,
            blocked_clients: queued_blocked_clients,
            entering,
        };
        let waiting = active.waiting.len();
        self.resize_transactions.active = Some(active);
        self.resize_transactions.queued = false;
        if waiting == 0 {
            self.complete_resize_transaction(generation, false);
            return;
        }

        self.resize_transactions.timer_update = ResizeTransactionTimerUpdate::Schedule {
            generation,
            delay: RESIZE_TRANSACTION_TIMEOUT,
        };
        trace!(
            generation,
            waiting, "started synchronized resize transaction"
        );
    }

    fn complete_resize_transaction(&mut self, generation: u64, timed_out: bool) {
        let Some(active) = self.resize_transactions.active.take() else {
            return;
        };
        if active.generation != generation {
            self.resize_transactions.active = Some(active);
            return;
        }

        if timed_out {
            self.log_resize_transaction_timeout(&active);
        }
        active.barrier.signal();
        self.closing_presentations
            .retain(|closing| closing.barrier != active.barrier);
        let queued = self.resize_transactions.queued;

        let source_order = self
            .resize_transactions
            .presented_order
            .clone()
            .unwrap_or_else(|| self.desktop.stacking_top_to_bottom().collect());
        let source_special = self
            .resize_transactions
            .presented_special
            .clone()
            .unwrap_or_default();
        let allow_geometry_handoffs = !queued
            && self.desktop.move_overlay().is_none()
            && self.tiled_resize.is_none()
            && self.floating_resize.is_none();
        let mut handoffs = Vec::new();
        for (view_id, target) in &active.targets {
            if !allow_geometry_handoffs || active.entering.contains(view_id) {
                continue;
            }
            let Some(view) = self.views.iter().find(|view| view.id() == *view_id) else {
                continue;
            };
            let Some((source_outer, source_content)) = view.presented_target() else {
                continue;
            };
            let Some(source_output) = view.presented_output_name().map(str::to_owned) else {
                continue;
            };
            let Some(source_order) = source_order.iter().position(|id| id == view_id) else {
                continue;
            };
            let Some(destination_order) = active.order.iter().position(|id| id == view_id) else {
                continue;
            };
            let held_outputs = self.resize_transactions.take_animation_hold(*view_id);
            let (source_outer, source_content) = held_outputs
                .iter()
                .find(|(name, _)| name == &source_output)
                .or_else(|| held_outputs.first())
                .and_then(|(_, projection)| {
                    Some((
                        animation_layout_rect(projection.geometry)?,
                        animation_layout_rect(projection.content_geometry)?,
                    ))
                })
                .unwrap_or((source_outer, source_content));
            let handoff = ViewGeometryHandoff {
                view_id: *view_id,
                source_outer,
                source_content,
                source_output,
                destination_outer: target.outer,
                destination_content: target.content,
                destination_output: target.output_name.clone(),
                source_order,
                destination_order,
                source_special: source_special.contains(view_id),
                destination_special: active.special.contains(view_id),
                held_outputs,
            };
            if handoff.family().is_some() {
                handoffs.push(handoff);
            }
        }
        self.resize_transactions.presented_order = Some(active.order);
        self.resize_transactions.presented_focus = Some(active.focus);
        self.resize_transactions.presented_special = Some(active.special);
        self.resize_transactions.presented_special_overlay = Some(active.special_overlay);
        for (view_id, target) in active.targets {
            let appearance = self.current_presented_appearance(view_id, target.outer);
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == view_id) {
                if let Some(appearance) = appearance {
                    view.set_presented_target(
                        target.outer,
                        target.content,
                        target.output_name,
                        appearance,
                    );
                }
            }
        }
        self.reconfigure_popups_for_output();
        self.resize_transactions
            .release_clients(active.blocked_clients);
        self.resize_transactions.timer_update = ResizeTransactionTimerUpdate::Cancel;

        self.resize_transactions.animation_holds.clear();
        if queued {
            self.resize_transactions.queued = false;
            self.begin_resize_transaction();
            return;
        }
        for handoff in handoffs {
            self.start_view_geometry_transition(handoff);
        }
        self.finish_resize_transactions();
        self.flush_deferred_x11_configures();
    }

    fn log_resize_transaction_timeout(&self, active: &ActiveResizeTransaction) {
        debug!(
            generation = active.generation,
            waiting = active.waiting.len(),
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
                presented = ?view.and_then(|view| view.presented_target()),
                presented_output = ?view.and_then(|view| view.presented_output_name()),
                logical_output = ?self.desktop.output_name_for_view(participant.view_id),
                "resize transaction participant remained unready"
            );
        }
    }

    fn clear_presented_targets(&mut self) {
        for view in &mut self.views {
            if !self.desktop.is_minimized(view.id()) {
                view.clear_presented_target();
            }
        }
        self.resize_transactions.presented_order = None;
        self.resize_transactions.presented_focus = None;
        self.resize_transactions.presented_special = None;
        self.resize_transactions.presented_special_overlay = None;
        self.resize_transactions.animation_holds.clear();
    }

    fn start_view_geometry_transition(&mut self, handoff: ViewGeometryHandoff) {
        let Some(family) = handoff.family() else {
            return;
        };
        let spec = match family {
            AnimationFamily::Move => self.animation_config.window_move(),
            AnimationFamily::Resize => self.animation_config.window_resize(),
        };
        if !self.animation_config.enabled() || !spec.enabled() || spec.duration().is_zero() {
            return;
        }
        let spread = self.view_move_blur_spread(handoff.view_id);
        let expanded_source = expand_layout_rect(handoff.source_outer, spread as i32);
        let expanded_destination = expand_layout_rect(handoff.destination_outer, spread as i32);
        let mut output_names = self.desktop.output_names_intersecting(expanded_source);
        for name in self
            .desktop
            .output_names_intersecting(expanded_destination)
            .into_iter()
            .chain(std::iter::once(handoff.source_output.clone()))
            .chain(std::iter::once(handoff.destination_output.clone()))
            .chain(handoff.held_outputs.iter().map(|(name, _)| name.clone()))
        {
            if !output_names.contains(&name) {
                output_names.push(name);
            }
        }
        let Some(destination) = animation_rect(handoff.destination_outer) else {
            tracing::warn!(view = ?handoff.view_id, "could not represent move animation destination");
            return;
        };
        let Some(default_source) = animation_rect(handoff.source_outer) else {
            tracing::warn!(view = ?handoff.view_id, "could not represent move animation source");
            return;
        };
        let outputs = output_names
            .into_iter()
            .filter_map(|name| {
                let bounds = animation_rect(self.desktop.output_bounds(&name)?)?;
                let source = handoff
                    .held_outputs
                    .iter()
                    .find_map(|(known, projection)| (known == &name).then_some(projection.geometry))
                    .unwrap_or(default_source);
                let source_content = handoff
                    .held_outputs
                    .iter()
                    .find_map(|(known, projection)| {
                        (known == &name).then_some(projection.content_geometry)
                    })
                    .unwrap_or(animation_rect(handoff.source_content)?);
                Some(TransitionOutput {
                    name,
                    bounds,
                    source,
                    source_content,
                    source_opacity: 1.0,
                })
            })
            .collect::<Vec<_>>();
        let descriptor = AnimationTransitionDescriptor {
            target: AnimationTarget::View(handoff.view_id),
            destination,
            destination_content: match animation_rect(handoff.destination_content) {
                Some(content) => content,
                None => {
                    tracing::warn!(view = ?handoff.view_id, "could not represent animation destination content");
                    return;
                }
            },
            destination_opacity: 1.0,
            clip: None,
            blur_spread: spread,
            interaction: AnimationInteraction::Interactive,
            family,
            outputs,
            spec,
            ownership: Some(AnimationOwnership {
                source_output: handoff.source_output.clone(),
                destination_output: handoff.destination_output.clone(),
                source_order: handoff.source_order,
                destination_order: handoff.destination_order,
                source_special: handoff.source_special,
                destination_special: handoff.destination_special,
            }),
        };
        match self.animations.start_on_next_frame(descriptor) {
            Ok(Some(transition)) => trace!(
                transition = transition.value(),
                view = ?handoff.view_id,
                source_output = handoff.source_output,
                destination_output = handoff.destination_output,
                source_order = handoff.source_order,
                destination_order = handoff.destination_order,
                ?family,
                "handed ready window geometry to animation state"
            ),
            Ok(None) => {}
            Err(error) => tracing::warn!(
                %error,
                view = ?handoff.view_id,
                "window geometry animation handoff fell back to the stable target"
            ),
        }
    }

    fn view_move_blur_spread(&self, view_id: ViewId) -> f64 {
        let Some(view) = self.views.iter().find(|view| view.id() == view_id) else {
            return 0.0;
        };
        let appearance = self.presented_appearance(view);
        let root_effect = appearance.forced_blur()
            || (appearance.blur_enabled()
                && !appearance.blur_vetoed()
                && crate::protocol::surface_tree_has_blur(view.root_surface()));
        let popup_effect =
            PopupManager::popups_for_surface(view.root_surface()).any(|(popup, _)| {
                self.popup_is_mapped(popup.wl_surface())
                    && (appearance.forced_popup_blur()
                        || crate::protocol::surface_tree_has_blur(popup.wl_surface()))
            });
        if root_effect || popup_effect {
            f64::from(MAX_MOVE_BLUR_SPREAD)
        } else {
            0.0
        }
    }
}

fn animation_rect(rectangle: LayoutRect) -> Option<GeometryRect> {
    Some(GeometryRect::new(
        GeometryPoint::new(
            f64::from(rectangle.location.0),
            f64::from(rectangle.location.1),
        )
        .ok()?,
        GeometrySize::new(f64::from(rectangle.size.0), f64::from(rectangle.size.1)).ok()?,
    ))
}

fn animation_layout_rect(rectangle: GeometryRect) -> Option<LayoutRect> {
    let rectangle = crate::animation::round_rect(rectangle).ok()?;
    Some(LayoutRect::new(
        (rectangle.location.x, rectangle.location.y),
        (rectangle.size.width, rectangle.size.height),
    ))
}

fn expand_layout_rect(rectangle: LayoutRect, spread: i32) -> LayoutRect {
    LayoutRect::new(
        (
            rectangle.location.0.saturating_sub(spread),
            rectangle.location.1.saturating_sub(spread),
        ),
        (
            rectangle.size.0.saturating_add(spread.saturating_mul(2)),
            rectangle.size.1.saturating_add(spread.saturating_mul(2)),
        ),
    )
}

fn move_overlay_order(
    order: impl Iterator<Item = ViewId>,
    overlay: Option<ViewId>,
) -> impl Iterator<Item = ViewId> {
    overlay
        .into_iter()
        .chain(order.filter(move |id| Some(*id) != overlay))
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

    use super::{
        ActiveResizeTransaction, SpecialPresentation, ViewGeometryHandoff, move_overlay_order,
        x11_covering_target,
    };
    use crate::desktop::DesktopState;
    use crate::layout::LayoutRect;
    use crate::shell::ShellState;

    #[test]
    fn held_special_overlay_visibility_overrides_mutated_logical_state() {
        let mut shell = ShellState::default();
        shell.resize_transactions.presented_special_overlay = Some(Some(SpecialPresentation {
            output_name: "held".to_owned(),
            bounds: LayoutRect::new((10, 20), (800, 600)),
        }));
        assert_eq!(
            shell.presented_special_output(),
            Some(("held", LayoutRect::new((10, 20), (800, 600))))
        );
        assert!(shell.special_workspace_presented_at((10.0, 20.0).into()));
        assert!(shell.special_workspace_presented_at((809.9, 619.9).into()));
        assert!(!shell.special_workspace_presented_at((810.0, 620.0).into()));
        assert!(!shell.special_workspace_presented_at((900.0, 100.0).into()));

        shell.resize_transactions.presented_special_overlay = Some(None);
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
    fn geometry_handoff_classifies_rigid_move_resize_and_rejection() {
        let base = ViewGeometryHandoff {
            view_id: crate::desktop::ViewId::test(1),
            source_outer: LayoutRect::new((0, 0), (400, 300)),
            source_content: LayoutRect::new((2, 2), (396, 296)),
            source_output: "A".to_owned(),
            destination_outer: LayoutRect::new((500, 20), (400, 300)),
            destination_content: LayoutRect::new((502, 22), (396, 296)),
            destination_output: "B".to_owned(),
            source_order: 2,
            destination_order: 0,
            source_special: false,
            destination_special: false,
            held_outputs: Vec::new(),
        };
        assert_eq!(base.family(), Some(crate::animation::AnimationFamily::Move));

        let mut resized = ViewGeometryHandoff {
            destination_outer: LayoutRect::new((500, 20), (401, 300)),
            ..base
        };
        assert_eq!(
            resized.family(),
            Some(crate::animation::AnimationFamily::Resize)
        );
        resized.destination_outer = LayoutRect::new((500, 20), (400, 300));
        resized.destination_content = LayoutRect::new((503, 22), (396, 296));
        assert_eq!(
            resized.family(),
            Some(crate::animation::AnimationFamily::Resize)
        );
        resized.destination_content = LayoutRect::new((502, 22), (396, 296));
        resized.destination_special = true;
        assert_eq!(resized.family(), None);
    }

    #[test]
    fn popup_reconfiguration_waits_for_an_active_transaction() {
        let mut shell = ShellState::default();
        assert!(shell.reconfigure_popups_if_transaction_idle());

        shell.resize_transactions.active = Some(ActiveResizeTransaction {
            generation: 1,
            barrier: Barrier::new(false),
            targets: Vec::new(),
            order: Vec::new(),
            focus: None,
            special: Vec::new(),
            special_overlay: None,
            waiting: Vec::new(),
            blocked_clients: Default::default(),
            entering: Vec::new(),
        });

        assert!(!shell.reconfigure_popups_if_transaction_idle());
    }
}
