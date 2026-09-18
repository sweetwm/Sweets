use smithay::{
    reexports::wayland_server::{Client, Resource, backend::ClientId},
    wayland::shell::xdg::ToplevelSurface,
};

use crate::desktop::ViewId;

use super::{ShellState, ViewKind};

/// the client behind one mapped view, which is what a ping or a force close
/// acts on
pub(crate) struct ViewOwner {
    pub(crate) kind: ViewKind,
    pub(crate) client: Option<Client>,
    pub(crate) toplevel: Option<ToplevelSurface>,
    pub(crate) app_id: Option<String>,
}

impl ShellState {
    pub(crate) fn focused_view(&self) -> Option<ViewId> {
        self.desktop.focused()
    }

    pub(crate) fn view_owner(&self, id: ViewId) -> Option<ViewOwner> {
        if !self.desktop.is_mapped(id) {
            return None;
        }
        let view = self.views.iter().find(|view| view.id() == id)?;
        Some(ViewOwner {
            kind: view.kind(),
            client: view.root_surface().client(),
            toplevel: view.xdg_toplevel().cloned(),
            app_id: view.metadata().app_id,
        })
    }

    /// marks every view the client owns. True when any view changed
    pub(crate) fn set_client_unresponsive(
        &mut self,
        client: &ClientId,
        unresponsive: bool,
    ) -> bool {
        let mut changed = false;
        for view in &mut self.views {
            if view.unresponsive == unresponsive || view.is_x11() {
                continue;
            }
            if view
                .root_surface()
                .client()
                .is_some_and(|owner| owner.id() == *client)
            {
                view.unresponsive = unresponsive;
                changed = true;
            }
        }
        changed
    }
}
