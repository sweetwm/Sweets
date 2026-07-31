use smithay::{
    delegate_xwayland_keyboard_grab, delegate_xwayland_shell,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Rectangle},
    wayland::{
        xwayland_keyboard_grab::XWaylandKeyboardGrabHandler,
        xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    },
    xwayland::{
        X11Surface, X11Wm, XwmHandler,
        xwm::{Reorder, ResizeEdge, X11Window, XwmId},
    },
};
use tracing::warn;

use super::State;

impl XWaylandShellHandler for State {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        self.xwayland_shell.as_mut().unwrap_or_else(|| {
            unreachable!("XWayland shell request received without its private global")
        })
    }
}

impl XWaylandKeyboardGrabHandler for State {
    fn keyboard_focus_for_xsurface(&self, _surface: &WlSurface) -> Option<Self::KeyboardFocus> {
        // Slice 3 deliberately admits no X11 windows or keyboard grabs.
        None
    }
}

impl XwmHandler for State {
    fn xwm_state(&mut self, _xwm: XwmId) -> &mut X11Wm {
        unreachable!("XWM state requested before Slice 4 starts an X11 window manager")
    }

    fn new_window(&mut self, _xwm: XwmId, _window: X11Surface) {
        warn!("ignored X11 window before XWM admission is implemented");
    }

    fn new_override_redirect_window(&mut self, _xwm: XwmId, _window: X11Surface) {
        warn!("ignored X11 override-redirect window before XWM admission is implemented");
    }

    fn map_window_request(&mut self, _xwm: XwmId, _window: X11Surface) {
        warn!("denied X11 map request before XWM admission is implemented");
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, _window: X11Surface) {
        warn!("ignored mapped X11 override-redirect window before XWM admission is implemented");
    }

    fn unmapped_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn destroyed_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn configure_request(
        &mut self,
        _xwm: XwmId,
        _window: X11Surface,
        _x: Option<i32>,
        _y: Option<i32>,
        _width: Option<u32>,
        _height: Option<u32>,
        _reorder: Option<Reorder>,
    ) {
        warn!("denied X11 configure request before XWM admission is implemented");
    }

    fn configure_notify(
        &mut self,
        _xwm: XwmId,
        _window: X11Surface,
        _geometry: Rectangle<i32, Logical>,
        _above: Option<X11Window>,
    ) {
    }

    fn resize_request(
        &mut self,
        _xwm: XwmId,
        _window: X11Surface,
        _button: u32,
        _resize_edge: ResizeEdge,
    ) {
        warn!("denied X11 resize request before XWM admission is implemented");
    }

    fn move_request(&mut self, _xwm: XwmId, _window: X11Surface, _button: u32) {
        warn!("denied X11 move request before XWM admission is implemented");
    }
}

delegate_xwayland_keyboard_grab!(State);
delegate_xwayland_shell!(State);
