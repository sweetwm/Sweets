use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::shell::{MappedToplevel, ToplevelMapKind};

use super::{State, pointer::PointerRelocation};

impl State {
    pub(in crate::protocol) fn consider_follow_new_window(&mut self, mapped: &MappedToplevel) {
        let config = self.input.pointer_config();
        if mapped.kind != ToplevelMapKind::Initial
            || !config.follow_new_window()
            || (mapped.dialog_like && !config.follow_new_window_dialogs())
            || !self.toplevel_has_keyboard_focus(&mapped.surface)
        {
            return;
        }
        self.pending_new_window_follow = Some(crate::protocol::PendingNewWindowFollow {
            surface: mapped.surface.clone(),
        });
    }

    pub(crate) fn finish_pending_new_window_follow(&mut self) {
        if self.pending_new_window_follow.is_none()
            || self.shell.presentation_transaction_is_active()
        {
            return;
        }
        let Some(pending) = self.pending_new_window_follow.take() else {
            return;
        };
        if self.is_session_locked()
            || self.pointer().is_grabbed()
            || !self.toplevel_has_keyboard_focus(&pending.surface)
        {
            return;
        }
        let Some(location) = self.shell.focused_new_toplevel_pointer_location() else {
            return;
        };
        self.relocate_pointer(
            location,
            self.input.pointer_time(),
            PointerRelocation::NewWindowFollow,
        );
    }

    fn toplevel_has_keyboard_focus(&self, surface: &WlSurface) -> bool {
        self.shell.is_focused_toplevel(surface)
            && self
                .keyboard
                .current_focus()
                .and_then(|focus| focus.wl_surface_owned())
                .as_ref()
                == Some(surface)
    }
}
