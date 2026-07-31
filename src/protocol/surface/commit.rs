use smithay::{
    backend::renderer::utils::on_commit_buffer_handler,
    output::Output,
    reexports::wayland_server::{
        Client,
        protocol::{wl_buffer, wl_output::WlOutput, wl_surface::WlSurface},
    },
    wayland::{
        buffer::BufferHandler,
        compositor::{
            CompositorClientState, CompositorHandler, CompositorState as SmithayCompositorState,
            add_blocker, add_pre_commit_hook,
        },
        output::OutputHandler,
        shm::{ShmHandler, ShmState},
    },
};

use crate::shell::SurfaceTransition;

use super::super::{ConnectionData, State};

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut SmithayCompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        // The listening socket is the only client insertion path until XWayland
        // support, and it always attaches ConnectionData.
        client
            .get_data::<ConnectionData>()
            .map(|data| &data.compositor)
            .unwrap_or_else(|| unreachable!("Sweets registers every client with ConnectionData"))
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, |state, _display, surface| {
            if let crate::shell::ResizeCommitAction::Block(barrier) =
                state.shell.handle_resize_pre_commit(surface)
            {
                add_blocker(surface, barrier);
            }
            if let crate::shell::ResizeCommitAction::Block(barrier) =
                state.shell.handle_close_pre_commit(surface)
            {
                add_blocker(surface, barrier);
            }
        });
    }

    fn new_subsurface(&mut self, surface: &WlSurface, parent: &WlSurface) {
        self.sync_new_subsurface_state(surface, parent);
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        let lock_commit = self.handle_session_lock_commit(surface);
        let cursor_changed = self.handle_cursor_surface_commit(surface);
        let dnd_icon_changed = self.handle_dnd_icon_commit(surface);
        let was_visible = self.surface_is_visible(surface);
        self.popup_manager.commit(surface);
        let input_method_mapping_changed = self.handle_input_method_popup_commit(surface);
        let layer_commit = self.layers.handle_commit(surface);
        if layer_commit.root_unmapped {
            self.dismiss_popups_for_root(surface);
        }
        if layer_commit.arranged {
            self.sync_layer_work_areas();
            self.reconfigure_layer_popups();
        }
        let transition = self.shell.handle_commit(surface);
        let membership_changed = input_method_mapping_changed
            || layer_commit.membership_changed
            || !matches!(transition, SurfaceTransition::None);
        let repair_pointer = match transition {
            SurfaceTransition::None => {
                layer_commit.membership_changed || input_method_mapping_changed
            }
            SurfaceTransition::Mapped(surface) => {
                if !self.is_session_locked() {
                    let change = self.shell.focus_toplevel(&surface);
                    self.apply_keyboard_focus(change);
                }
                true
            }
            SurfaceTransition::Unmapped(surface) => {
                self.cancel_window_grab_for_surface(&surface);
                self.dismiss_popups_for_root(&surface);
                true
            }
            SurfaceTransition::PopupMapped | SurfaceTransition::PopupUnmapped => true,
        };
        self.repair_keyboard_focus();
        if membership_changed {
            self.sync_surface_output_membership();
            self.sync_foreign_toplevel_protocol();
        }
        if repair_pointer {
            self.repair_pointer();
        }
        if lock_commit
            || cursor_changed
            || dnd_icon_changed
            || input_method_mapping_changed
            || layer_commit.redraw
            || was_visible
            || self.surface_is_visible(surface)
        {
            self.redraw_requested = true;
        }
    }

    fn destroyed(&mut self, surface: &WlSurface) {
        let was_visible = self.surface_is_visible(surface);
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
            self.sync_layer_work_areas();
            self.reconfigure_layer_popups();
        }
        if self.shell.remove_surface(surface) || removed_layer {
            for output in &self.outputs {
                output.output.leave(surface);
            }
            self.repair_keyboard_focus();
            self.sync_foreign_toplevel_protocol();
        }
        self.repair_pointer();
        self.redraw_requested |= was_visible || input_method_popup_removed;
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
    }
}
