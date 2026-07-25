use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Size},
};
use tracing::info;

use crate::{desktop::DesktopState, layout::LayoutRect};

mod configure;
mod hit_test;
mod lifecycle;
mod popup;
mod view;

pub(crate) use hit_test::{PointerTarget, SceneSurface};
use popup::Popup;
use view::View;

#[derive(Default)]
pub(crate) struct ShellState {
    desktop: DesktopState,
    views: Vec<View>,
    popups: Vec<Popup>,
    delivered_focus: Option<WlSurface>,
}

impl ShellState {
    pub(crate) fn set_output_size(&mut self, size: Option<Size<i32, Logical>>) {
        let bounds = size
            .filter(|size| size.w > 0 && size.h > 0)
            .map(|size| LayoutRect::new((0, 0), (size.w, size.h)));
        if !self.desktop.set_output_bounds(bounds) {
            return;
        }

        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
    }

    pub(crate) fn focus_toplevel(&mut self, surface: &WlSurface) -> Option<KeyboardFocusChange> {
        let id = self
            .views
            .iter()
            .find(|view| view.surface() == surface)
            .map(View::id)?;
        if !self.desktop.focus(id) {
            return self.deliver_keyboard_focus();
        }

        self.sync_toplevel_configures();
        self.deliver_keyboard_focus()
    }

    pub(crate) fn is_focused_toplevel(&self, surface: &WlSurface) -> bool {
        self.views
            .iter()
            .find(|view| view.surface() == surface)
            .is_some_and(|view| {
                self.desktop.is_mapped(view.id()) && self.desktop.focused() == Some(view.id())
            })
    }

    pub(crate) fn repair_keyboard_focus(&mut self) -> Option<KeyboardFocusChange> {
        let previous = self.desktop.focused();
        self.desktop.repair_focus();
        if previous != self.desktop.focused() {
            self.sync_toplevel_configures();
        }
        self.deliver_keyboard_focus()
    }

    fn deliver_keyboard_focus(&mut self) -> Option<KeyboardFocusChange> {
        let next = self.desktop.focused().and_then(|focused| {
            self.views
                .iter()
                .find(|view| view.id() == focused && self.desktop.is_mapped(focused))
                .map(|view| view.surface().clone())
        });
        if self.delivered_focus == next {
            return None;
        }

        self.delivered_focus.clone_from(&next);
        match next {
            Some(surface) => {
                info!(surface = ?surface.id(), "focused XDG toplevel");
                Some(KeyboardFocusChange::Set(surface))
            }
            None => {
                info!("cleared XDG toplevel focus");
                Some(KeyboardFocusChange::Clear)
            }
        }
    }
}

pub(crate) enum SurfaceTransition {
    None,
    Mapped(WlSurface),
    Unmapped(WlSurface),
    PopupMapped(WlSurface),
    PopupUnmapped(WlSurface),
}

pub(crate) enum KeyboardFocusChange {
    Set(WlSurface),
    Clear,
}
