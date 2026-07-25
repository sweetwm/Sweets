use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Size},
};
use tracing::info;

use crate::{
    desktop::{CycleDirection, DesktopState, Direction, ResizeDirection},
    layout::LayoutRect,
};

mod configure;
mod grab;
mod hit_test;
mod lifecycle;
mod popup;
mod view;

pub(crate) use grab::WindowGrabStart;
pub(crate) use hit_test::{PointerTarget, SceneSurface};
use popup::Popup;
use view::View;

#[derive(Default)]
pub(crate) struct ShellState {
    desktop: DesktopState,
    views: Vec<View>,
    popups: Vec<Popup>,
    delivered_focus: Option<WlSurface>,
    floating_resize: Option<FloatingResize>,
}

struct FloatingResize {
    view_id: crate::desktop::ViewId,
    configure_in_flight: bool,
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

    pub(crate) fn close_focused(&self) -> bool {
        let Some(focused) = self.desktop.focused() else {
            return false;
        };
        let Some(view) = self.views.iter().find(|view| view.id() == focused) else {
            return false;
        };
        view.send_close();
        true
    }

    pub(crate) fn cycle_focus(&mut self, direction: CycleDirection) -> Option<KeyboardFocusChange> {
        if self.desktop.cycle_focus(direction) {
            self.sync_toplevel_configures();
        }
        self.deliver_keyboard_focus()
    }

    pub(crate) fn focus_direction(&mut self, direction: Direction) -> Option<KeyboardFocusChange> {
        let geometry = self.committed_tiled_geometry();
        if self.desktop.focus_direction(direction, &geometry) {
            self.sync_toplevel_configures();
        }
        self.deliver_keyboard_focus()
    }

    pub(crate) fn move_focused(&mut self, direction: Direction) -> bool {
        let geometry = self.committed_tiled_geometry();
        if !self.desktop.move_focused(direction, &geometry) {
            return false;
        }
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn resize_master(&mut self, direction: ResizeDirection) -> bool {
        if !self.desktop.resize_master(direction) {
            return false;
        }
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn toggle_focused_floating(&mut self) -> bool {
        let Some(focused) = self.desktop.focused() else {
            return false;
        };
        let preferred_size = self
            .views
            .iter()
            .find(|view| view.id() == focused)
            .and_then(View::committed_size)
            .unwrap_or((640, 480));
        if !self.desktop.toggle_focused_floating(preferred_size) {
            return false;
        }
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        true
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

    fn committed_tiled_geometry(&self) -> Vec<(crate::desktop::ViewId, LayoutRect)> {
        self.views
            .iter()
            .filter_map(|view| {
                let target = self.desktop.target(view.id())?;
                let committed = view.committed_logical_rect(target)?;
                Some((view.id(), committed))
            })
            .collect()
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
