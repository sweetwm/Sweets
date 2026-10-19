use smithay::{
    backend::input::InputTime,
    input::pointer::{CursorImageStatus, Focus},
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    wayland::compositor::get_parent,
};
use tracing::debug;

use crate::desktop::{GrabKind, ResizeEdge};

use super::{BTN_LEFT, BTN_RIGHT, WindowGrab, cursor_for_grab};
use crate::{
    protocol::{State, pointer_extensions::PointerSuspension},
    shell::WindowGrabSource,
};

const BTN_MIDDLE: u32 = 0x112;
const BTN_SIDE: u32 = 0x113;
const BTN_EXTRA: u32 = 0x114;

impl State {
    pub(in crate::protocol) fn try_x11_client_window_grab(
        &mut self,
        surface: &WlSurface,
        x11_button: u32,
        requested: GrabKind,
    ) {
        if self.is_session_locked() || self.input_method_is_suspended() {
            debug!(
                surface = ?surface.id(),
                x11_button,
                "denied X11 window grab while desktop interactions are suspended"
            );
            return;
        }
        let Some(button) = x11_button_to_evdev(x11_button) else {
            debug!(
                surface = ?surface.id(),
                x11_button,
                "denied X11 window grab with unsupported X button"
            );
            return;
        };
        if !self.input.pointer_button_is_pressed(button) {
            debug!(
                surface = ?surface.id(),
                x11_button,
                button,
                "denied X11 window grab without a pressed initiating button"
            );
            return;
        }

        let pointer = self.pointer.clone();
        let Some((serial, start_data, existing_window_grab)) = pointer.with_grab(|serial, grab| {
            (
                serial,
                grab.start_data().clone(),
                grab.as_any().downcast_ref::<WindowGrab>().is_some(),
            )
        }) else {
            debug!(
                surface = ?surface.id(),
                x11_button,
                "denied X11 window grab without an implicit pointer grab"
            );
            return;
        };
        let valid_focus = start_data
            .focus
            .as_ref()
            .and_then(|(focus, _)| focus.wl_surface_owned())
            .is_some_and(|focus| root_surface(&focus) == *surface);
        let focused_toplevel = self.shell.is_focused_toplevel(surface);
        if !valid_grab_evidence(
            button,
            start_data.button,
            valid_focus,
            focused_toplevel,
            existing_window_grab,
        ) {
            debug!(
                surface = ?surface.id(),
                x11_button,
                button,
                start_button = start_data.button,
                valid_focus,
                existing_window_grab,
                "denied X11 window grab without the matching focused implicit grab"
            );
            return;
        }

        let Some(target) =
            self.shell
                .begin_window_grab(surface, requested, WindowGrabSource::Client)
        else {
            return;
        };
        let requested = target.grab_kind(requested);
        let grab = WindowGrab {
            start_data,
            target,
            surface: surface.clone(),
            kind: requested,
            forward_buttons: true,
            point_map: super::WindowPointMap::Desktop,
        };
        self.suspend_pointer_interactions(PointerSuspension::Grab, InputTime::now());
        pointer.set_grab(self, grab, serial, Focus::Clear);
        self.set_cursor_image(CursorImageStatus::Named(cursor_for_grab(requested)));
        self.redraw_requested = true;
        debug!(
            surface = ?surface.id(),
            x11_button,
            button,
            ?requested,
            "accepted X11 client window grab"
        );
    }
}

fn x11_button_to_evdev(button: u32) -> Option<u32> {
    match button {
        1 => Some(BTN_LEFT),
        2 => Some(BTN_MIDDLE),
        3 => Some(BTN_RIGHT),
        8 => Some(BTN_SIDE),
        9 => Some(BTN_EXTRA),
        _ => None,
    }
}

fn valid_grab_evidence(
    requested_button: u32,
    start_button: u32,
    valid_focus: bool,
    focused_toplevel: bool,
    existing_window_grab: bool,
) -> bool {
    requested_button == start_button && valid_focus && focused_toplevel && !existing_window_grab
}

fn root_surface(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

pub(in crate::protocol) fn resize_edge_from_x11(
    edge: smithay::xwayland::xwm::ResizeEdge,
) -> ResizeEdge {
    use smithay::xwayland::xwm::ResizeEdge as X11Edge;

    match edge {
        X11Edge::Top => ResizeEdge::new(false, false, true, false),
        X11Edge::Bottom => ResizeEdge::new(false, false, false, true),
        X11Edge::Left => ResizeEdge::new(true, false, false, false),
        X11Edge::TopLeft => ResizeEdge::new(true, false, true, false),
        X11Edge::BottomLeft => ResizeEdge::new(true, false, false, true),
        X11Edge::Right => ResizeEdge::new(false, true, false, false),
        X11Edge::TopRight => ResizeEdge::new(false, true, true, false),
        X11Edge::BottomRight => ResizeEdge::new(false, true, false, true),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BTN_EXTRA, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, BTN_SIDE, resize_edge_from_x11,
        valid_grab_evidence, x11_button_to_evdev,
    };
    use crate::desktop::ResizeEdge;

    #[test]
    fn pointer_buttons_map_to_evdev_without_treating_scroll_as_a_grab() {
        assert_eq!(x11_button_to_evdev(1), Some(BTN_LEFT));
        assert_eq!(x11_button_to_evdev(2), Some(BTN_MIDDLE));
        assert_eq!(x11_button_to_evdev(3), Some(BTN_RIGHT));
        assert_eq!(x11_button_to_evdev(4), None);
        assert_eq!(x11_button_to_evdev(5), None);
        assert_eq!(x11_button_to_evdev(8), Some(BTN_SIDE));
        assert_eq!(x11_button_to_evdev(9), Some(BTN_EXTRA));
    }

    #[test]
    fn every_resize_edge_maps_to_the_common_grab_policy() {
        use smithay::xwayland::xwm::ResizeEdge as X11Edge;

        assert_eq!(
            resize_edge_from_x11(X11Edge::TopLeft),
            ResizeEdge::new(true, false, true, false)
        );
        assert_eq!(
            resize_edge_from_x11(X11Edge::BottomRight),
            ResizeEdge::new(false, true, false, true)
        );
        assert_eq!(
            resize_edge_from_x11(X11Edge::Right),
            ResizeEdge::new(false, true, false, false)
        );
    }

    #[test]
    fn grab_requires_matching_button_exact_focus_and_no_existing_window_grab() {
        assert!(valid_grab_evidence(272, 272, true, true, false));
        assert!(!valid_grab_evidence(272, 273, true, true, false));
        assert!(!valid_grab_evidence(272, 272, false, true, false));
        assert!(!valid_grab_evidence(272, 272, true, false, false));
        assert!(!valid_grab_evidence(272, 272, true, true, true));
    }
}
