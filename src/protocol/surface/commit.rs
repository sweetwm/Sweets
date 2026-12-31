use smithay::{
    backend::renderer::utils::on_commit_buffer_handler,
    output::Output,
    reexports::wayland_server::{
        Client, Resource,
        protocol::{wl_buffer, wl_output::WlOutput, wl_surface::WlSurface},
    },
    wayland::{
        buffer::BufferHandler,
        compositor::{
            CompositorClientState, CompositorHandler, CompositorState as SmithayCompositorState,
            SurfaceAttributes, add_blocker, add_pre_commit_hook, with_states,
        },
        output::OutputHandler,
        shm::{ShmHandler, ShmState},
    },
};

use crate::shell::{SceneSurface, SurfaceTransition, has_pending_buffer_removal};

use super::super::{State, client::compositor_state_for_client};

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut SmithayCompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        compositor_state_for_client(client)
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        self.track_surface(surface);
        add_pre_commit_hook::<Self, _>(surface, |state, _display, surface| {
            state.frame_diagnostics.prepare_commit(surface);
            state.track_commit_timer(surface);
            state.prepare_explicit_sync_commit(surface);
            // registered here, alongside the real acquire point, so the
            // transaction observes the same ordering a GPU client produces.
            if let Some(deferred) = state.deferred_commits.as_mut()
                && let Some(barrier) = deferred.defer(surface)
            {
                add_blocker(surface, barrier);
            }
            if let crate::shell::ResizeCommitAction::Block(barrier) =
                state.shell.handle_resize_pre_commit(surface)
            {
                add_blocker(surface, barrier);
            }
            if has_pending_buffer_removal(surface) {
                let close_pointer = state.close_focus_pointer(surface);
                if let crate::shell::ResizeCommitAction::Block(barrier) =
                    state.shell.handle_close_pre_commit(surface, close_pointer)
                {
                    add_blocker(surface, barrier);
                }
            }
        });
    }

    fn new_subsurface(&mut self, surface: &WlSurface, parent: &WlSurface) {
        self.sync_new_subsurface_state(surface, parent);
    }

    fn commit(&mut self, surface: &WlSurface) {
        self.applied_commits += 1;
        self.track_fifo_barrier(surface);
        let pointer = self.input.pointer_location;
        let fullscreen_under_pointer = self.shell.presented_fullscreen_at(pointer);
        on_commit_buffer_handler::<Self>(surface);
        super::super::tearing::observe_applied_commit(surface);
        self.associate_legacy_x11_commit(surface);
        let lock_commit = self.handle_session_lock_commit(surface);
        let cursor_changed = self.handle_cursor_surface_commit(surface);
        let dnd_icon_changed = self.handle_dnd_icon_commit(surface);
        let window = self.settled_window_surfaces(surface);
        let was_visible = !window.is_empty()
            || self.surface_is_visible(surface)
            || self.switcher_preview_contains_surface(surface);
        self.popup_manager.commit(surface);
        let input_method_mapping_changed = self.handle_input_method_popup_commit(surface);
        let layer_commit = self.layers.handle_commit(surface);
        if layer_commit.root_unmapped {
            self.dismiss_popups_for_root(surface);
        } else if layer_commit.lost_keyboard_interactivity
            && self.popup_grab.as_ref().is_some_and(|active| {
                active.root == *surface && self.keyboard.has_grab(active.grab.serial())
            })
        {
            tracing::debug!(surface = ?surface.id(), "ended popup grab after layer gave up keyboard input");
            self.end_popup_grab_for_root(surface);
            self.cleanup_popups();
        }
        if layer_commit.arranged {
            let work_area_changed = self.sync_layer_work_areas();
            self.reconfigure_layer_popups();
            if layer_commit.root_mapped {
                self.consider_layer_open_animation(surface, work_area_changed);
            }
            if layer_commit.root_unmapped {
                self.arm_layer_close_animations(work_area_changed);
            }
        }
        let transition =
            self.shell
                .handle_commit(surface, self.opening_pointer(), !self.is_session_locked());
        self.sync_view_capture_constraints();
        let membership_changed = input_method_mapping_changed
            || layer_commit.membership_changed
            || !matches!(transition, SurfaceTransition::None);
        let toplevel_membership_changed = matches!(
            &transition,
            SurfaceTransition::Mapped(_) | SurfaceTransition::Unmapped(_)
        );
        let mut mapped_toplevel = None;
        let repair_pointer = match transition {
            SurfaceTransition::None => {
                layer_commit.membership_changed || input_method_mapping_changed
            }
            SurfaceTransition::Mapped(mapped) => {
                if !self.is_session_locked() {
                    self.apply_mapped_toplevel_focus(&mapped);
                    let mapped_has_keyboard_focus = self
                        .keyboard
                        .current_focus()
                        .and_then(|target| target.wl_surface_owned())
                        .is_some_and(|surface| surface == mapped.surface);
                    // map admission selects and configures the view before
                    // wl_keyboard.enter is delivered. Send one post-enter
                    // configure so synchronous client dialogs do not wait
                    // indefinitely with an unpresented first frame.
                    self.shell.resend_xdg_toplevel_configure_after_map(
                        &mapped.surface,
                        mapped_has_keyboard_focus,
                    );
                }
                mapped_toplevel = Some(mapped);
                true
            }
            SurfaceTransition::Unmapped(surface) => {
                self.cancel_window_grab_for_surface(&surface);
                self.dismiss_popups_for_root(&surface);
                self.leave_surface_outputs(&surface);
                true
            }
            SurfaceTransition::PopupMapped => true,
            SurfaceTransition::PopupUnmapped => {
                self.leave_surface_outputs(surface);
                true
            }
        };
        self.repair_keyboard_focus();
        if let Some(mapped) = mapped_toplevel.as_ref() {
            self.consider_follow_new_window(mapped);
        }
        if membership_changed {
            self.sync_surface_output_membership();
            self.sync_foreign_toplevel_protocol();
        }
        if toplevel_membership_changed {
            self.sync_workspace_protocol();
        }
        if repair_pointer || fullscreen_under_pointer != self.shell.presented_fullscreen_at(pointer)
        {
            self.repair_pointer();
        }
        let redraw = lock_commit
            || cursor_changed
            || dnd_icon_changed
            || input_method_mapping_changed
            || layer_commit.redraw
            || was_visible
            || self.surface_is_visible(surface)
            || self.switcher_preview_contains_surface(surface);
        if redraw && (membership_changed || !self.redraw_window_in_place(surface, &window)) {
            self.redraw_requested = true;
        }
        let callback_requests = with_states(surface, |states| {
            states
                .cached_state
                .get::<SurfaceAttributes>()
                .current()
                .frame_callbacks
                .len() as u64
        });
        self.frame_diagnostics
            .record_commit(surface, callback_requests, redraw);
    }

    fn destroyed(&mut self, surface: &WlSurface) {
        let close_pointer = self.close_focus_pointer(surface);
        let repair_pointer = self.surface_owns_pointer_target(surface);
        self.cancel_explicit_sync_surface(surface);
        self.forget_surface(surface);
        let was_visible =
            self.surface_is_visible(surface) || self.switcher_preview_contains_surface(surface);
        self.xdg_foreign_surface_destroyed(surface);
        let input_method_popup_removed = self.remove_input_method_popup_surface(surface);
        self.pointer_surface_destroyed(surface);
        self.cancel_window_grab_for_surface(surface);
        self.forget_cursor_surface(surface);
        self.forget_dnd_icon_surface(surface);
        let layer_root = self.layers.is_layer_root(surface);
        if layer_root {
            self.dismiss_popups_for_root(surface);
        }
        let removed_layer = self.layers.remove_surface(surface);
        if removed_layer {
            let work_area_changed = self.sync_layer_work_areas();
            self.arm_layer_close_animations(work_area_changed);
            self.reconfigure_layer_popups();
        }
        if self.shell.remove_surface(surface, close_pointer) || removed_layer {
            self.leave_surface_outputs(surface);
            self.repair_keyboard_focus();
            self.sync_foreign_toplevel_protocol();
            self.sync_workspace_protocol();
        }
        if repair_pointer {
            self.repair_pointer();
        }
        self.redraw_requested |= was_visible || input_method_popup_removed;
    }
}

impl State {
    /// Asks to redraw only the outputs of a window that a commit left where it was, and returns
    /// whether that is enough. A window that moved or resized takes its shadow along, which can
    /// reach other outputs, and a surface that is no window has no such list
    fn redraw_window_in_place(&mut self, surface: &WlSurface, before: &[SceneSurface]) -> bool {
        if before.is_empty() {
            return false;
        }
        let after = self.settled_window_surfaces(surface);
        after.len() == before.len()
            && after.iter().zip(before).all(|(a, b)| a.same_place(b))
            && self.request_window_redraw(&after)
    }
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl OutputHandler for State {
    fn output_bound(&mut self, output: Output, wl_output: WlOutput) {
        self.workspace_manager.output_bound(&output, &wl_output);
        self.foreign_toplevel.output_bound(&output, &wl_output);
        self.track_bound_output(output, &wl_output);
    }
}
