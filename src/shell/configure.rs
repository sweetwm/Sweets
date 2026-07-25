use smithay::reexports::wayland_server::Resource;
use tracing::trace;

use super::ShellState;

impl ShellState {
    pub(super) fn sync_toplevel_configures(&mut self) {
        let focused = self.desktop.focused();
        for view in &mut self.views {
            if !self.desktop.is_mapped(view.id()) {
                continue;
            }

            let target = self.desktop.target(view.id());
            let active = focused == Some(view.id());
            if let Some(serial) = view.sync_configure(target, active) {
                trace!(
                    view = ?view.id(),
                    surface = ?view.surface().id(),
                    ?serial,
                    ?target,
                    active,
                    "configured tiled XDG toplevel"
                );
            }
        }
    }
}
