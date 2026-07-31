use std::time::Duration;

use smithay::{
    reexports::wayland_server::{Client, Resource, protocol::wl_surface::WlSurface},
    utils::Serial,
    wayland::{
        compositor::{Barrier, BufferAssignment, SurfaceAttributes, with_states},
        shell::xdg::XdgToplevelSurfaceData,
    },
};
use tracing::{debug, trace};

use crate::{desktop::ViewId, layout::LayoutRect};

use super::ShellState;

mod readiness;
mod state;

use readiness::{ResizeParticipant, content_requires_commit, pending_window_size};
pub(super) use state::ResizeTransactions;
use state::{ActiveResizeTransaction, PresentedTarget};
pub(crate) use state::{ResizeCommitAction, ResizeTransactionTimerUpdate};

const RESIZE_TRANSACTION_TIMEOUT: Duration = Duration::from_millis(300);

impl ShellState {
    pub(super) fn capture_resize_presentation(&mut self) {
        if self.resize_transactions.is_active() {
            return;
        }
        self.resize_transactions.presented_order =
            Some(self.desktop.stacking_top_to_bottom().collect::<Vec<_>>());
        self.resize_transactions.presented_focus = Some(self.desktop.focused());
        let targets = self
            .views
            .iter()
            .filter_map(|view| {
                let id = view.id();
                Some((
                    id,
                    self.desktop.target(id)?,
                    self.desktop.content_target(id)?,
                    self.desktop.output_name_for_view(id)?.to_owned(),
                ))
            })
            .collect::<Vec<_>>();
        for (id, outer, content, output_name) in targets {
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.set_presented_target(outer, content, output_name);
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
        self.begin_close_presentation(surface, true)
            .map_or(ResizeCommitAction::None, ResizeCommitAction::Block)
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
            .find(|view| view.surface() == surface)
            .map(|view| view.id())?;
        if !self.desktop.is_visible(view_id)
            || !self
                .presentation_order()
                .any(|candidate| candidate == view_id)
        {
            return None;
        }
        let output_name = self.presented_output_name(view_id).map(str::to_owned)?;
        let held_focus = self.desktop.focused() == Some(view_id);
        let urgent = self.desktop.is_urgent(view_id);

        self.capture_resize_presentation();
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
                active.blocked_clients.push(client);
            }
            active.barrier.clone()
        };
        self.closing_presentations.push(super::ClosingPresentation {
            view_id,
            output_name,
            barrier: barrier.clone(),
            held_focus,
            urgent,
        });
        trace!(
            ?view_id,
            "holding closing presentation for workspace reflow"
        );
        Some(barrier)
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
        let Some(view_id) = self
            .views
            .iter()
            .find(|view| view.surface() == surface)
            .map(|view| view.id())
        else {
            return ResizeCommitAction::None;
        };
        let Some(commit_serial) = last_acked_serial(surface) else {
            return ResizeCommitAction::None;
        };
        let committed_size = pending_window_size(surface).or_else(|| {
            self.views
                .iter()
                .find(|view| view.id() == view_id)
                .and_then(|view| view.committed_size())
        });
        let generation = {
            let Some(active) = self.resize_transactions.active.as_mut() else {
                return ResizeCommitAction::None;
            };
            let Some(index) = active.waiting.iter().position(|participant| {
                participant.view_id == view_id
                    && participant.is_ready(commit_serial, committed_size)
            }) else {
                trace!(
                    ?view_id,
                    ?commit_serial,
                    ?committed_size,
                    "resize transaction commit does not cover its target yet"
                );
                return ResizeCommitAction::None;
            };

            let participant = active.waiting.remove(index);
            trace!(
                ?view_id,
                required = ?participant.serial,
                committed = ?commit_serial,
                remaining = active.waiting.len(),
                generation = active.generation,
                "resize transaction participant is ready"
            );
            if !active.waiting.is_empty() {
                if let Some(client) = surface.client() {
                    active.blocked_clients.push(client);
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

    pub(super) fn forget_resize_view(&mut self, view_id: ViewId) {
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
                let presented = view.presented_target()?;
                let presented_output = view.presented_output_name()?;
                let target = PresentedTarget {
                    outer: self.desktop.target(id)?,
                    content: self.desktop.content_target(id)?,
                    output_name: self.desktop.output_name_for_view(id)?.to_owned(),
                };
                // Equal geometry is not sufficient when a hidden view re-enters:
                // its current client buffer may no longer cover the saved slot.
                let entering_presentation =
                    presented_order.is_some_and(|order| !order.contains(&id));
                (presented != (target.outer, target.content)
                    || presented_output != target.output_name
                    || entering_presentation)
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
            return;
        }

        let mut waiting = Vec::new();
        for (view_id, target, presented, entering_presentation) in &targets {
            let size_changed = presented.1.size != target.content.size;
            let committed_size = self
                .views
                .iter()
                .find(|view| view.id() == *view_id)
                .and_then(|view| view.committed_size());
            let mut serial = self.sync_toplevel_configure_to(*view_id, Some(target.content));
            if *entering_presentation
                && content_requires_commit(
                    size_changed,
                    true,
                    serial.is_some(),
                    target.content.size,
                    committed_size,
                )
                && serial.is_none()
            {
                serial = self
                    .views
                    .iter()
                    .find(|view| view.id() == *view_id)
                    .and_then(|view| view.resend_configure());
            }
            if content_requires_commit(
                size_changed,
                *entering_presentation,
                serial.is_some(),
                target.content.size,
                committed_size,
            ) && let Some(serial) = serial
            {
                waiting.push(ResizeParticipant {
                    view_id: *view_id,
                    serial,
                    target_size: target.content.size,
                });
            }
        }

        let generation = self.resize_transactions.next_generation();
        let active = ActiveResizeTransaction {
            generation,
            barrier: queued_barrier.unwrap_or_else(|| Barrier::new(false)),
            targets: targets
                .into_iter()
                .map(|(view_id, target, _, _)| (view_id, target))
                .collect(),
            order: self.desktop.stacking_top_to_bottom().collect(),
            focus: self.desktop.focused(),
            waiting,
            blocked_clients: queued_blocked_clients,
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
            debug!(
                generation,
                waiting = active.waiting.len(),
                "resize transaction timed out"
            );
        }
        active.barrier.signal();
        self.closing_presentations
            .retain(|closing| closing.barrier != active.barrier);
        self.resize_transactions.presented_order = Some(active.order);
        self.resize_transactions.presented_focus = Some(active.focus);
        for (view_id, target) in active.targets {
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == view_id) {
                view.set_presented_target(target.outer, target.content, target.output_name);
            }
        }
        self.reconfigure_popups_for_output();
        self.resize_transactions
            .release_clients(active.blocked_clients);
        self.resize_transactions.timer_update = ResizeTransactionTimerUpdate::Cancel;

        if self.resize_transactions.queued {
            self.resize_transactions.queued = false;
            self.begin_resize_transaction();
        } else {
            self.finish_resize_transactions();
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
    }
}

fn move_overlay_order(
    order: impl Iterator<Item = ViewId>,
    overlay: Option<ViewId>,
) -> impl Iterator<Item = ViewId> {
    overlay
        .into_iter()
        .chain(order.filter(move |id| Some(*id) != overlay))
}

fn last_acked_serial(surface: &WlSurface) -> Option<Serial> {
    with_states(surface, |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()?
            .lock()
            .ok()?
            .last_acked
            .as_ref()
            .map(|configure| configure.serial)
    })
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
    use super::move_overlay_order;
    use crate::desktop::DesktopState;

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
}
