use smithay::{
    input::{SeatHandler, SeatState, dnd::DndGrabHandler},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Rectangle},
    wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    xwayland::{
        X11Surface, X11Wm, XwmHandler,
        xwm::{Reorder, ResizeEdge, WmWindowProperty, X11Window, XwmId},
    },
};
use tracing::{trace, warn};

use super::RuntimeState;

impl XWaylandShellHandler for RuntimeState {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        self.compositor.xwayland_shell_state_mut()
    }

    fn surface_associated(&mut self, _xwm: XwmId, root: WlSurface, surface: X11Surface) {
        self.compositor.x11_associate_surface(surface, root);
    }
}

impl SeatHandler for RuntimeState {
    type KeyboardFocus = X11Surface;
    type PointerFocus = X11Surface;
    type TouchFocus = X11Surface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.xwm_seat_state
    }
}

impl DndGrabHandler for RuntimeState {}

impl XwmHandler for RuntimeState {
    fn xwm_state(&mut self, xwm: XwmId) -> &mut X11Wm {
        self.compositor.xwm_mut(xwm)
    }

    fn new_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_new_window(window);
    }

    fn new_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_new_override_redirect(window);
    }

    fn map_window_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_map_window(window);
    }

    fn map_window_notify(&mut self, _xwm: XwmId, _window: X11Surface) {
        self.compositor.retry_legacy_x11_associations();
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_map_override_redirect(window);
    }

    fn unmapped_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_unmap_window(window);
    }

    fn destroyed_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_remove_window(window.window_id());
    }

    fn configure_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        width: Option<u32>,
        height: Option<u32>,
        reorder: Option<Reorder>,
    ) {
        self.compositor
            .x11_configure_request(&window, x, y, width, height, reorder);
    }

    fn configure_notify(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        geometry: Rectangle<i32, Logical>,
        above: Option<X11Window>,
    ) {
        self.compositor
            .x11_configure_notify(window, geometry, above);
    }

    fn property_notify(&mut self, _xwm: XwmId, window: X11Surface, _property: WmWindowProperty) {
        self.compositor.x11_property_changed(window.window_id());
    }

    fn maximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_set_maximized(window.window_id(), true);
    }

    fn unmaximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_set_maximized(window.window_id(), false);
    }

    fn fullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_set_fullscreen(window.window_id(), true);
    }

    fn unfullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor
            .x11_set_fullscreen(window.window_id(), false);
    }

    fn minimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_set_minimized(window.window_id(), true);
    }

    fn unminimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_set_minimized(window.window_id(), false);
    }

    fn active_window_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        timestamp: u32,
        currently_active_window: Option<X11Surface>,
    ) {
        self.compositor.x11_active_window_request(
            window.window_id(),
            timestamp,
            currently_active_window.map(|window| window.window_id()),
        );
    }

    fn above_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor
            .x11_set_stacking(window.window_id(), crate::desktop::StackingClass::Above);
    }

    fn unabove_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor
            .x11_set_stacking(window.window_id(), crate::desktop::StackingClass::Normal);
    }

    fn below_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor
            .x11_set_stacking(window.window_id(), crate::desktop::StackingClass::Below);
    }

    fn unbelow_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor
            .x11_set_stacking(window.window_id(), crate::desktop::StackingClass::Normal);
    }

    fn demands_attention_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_set_attention(window.window_id(), true);
    }

    fn undemands_attention_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.compositor.x11_set_attention(window.window_id(), false);
    }

    fn stick_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let _ = window.set_sticky(false);
        trace!(
            window = window.window_id(),
            "ignored unsupported X11 sticky state"
        );
    }

    fn unstick_request(&mut self, _xwm: XwmId, window: X11Surface) {
        trace!(
            window = window.window_id(),
            "ignored unsupported X11 unsticky state"
        );
    }

    fn shade_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let _ = window.set_shaded(false);
        trace!(
            window = window.window_id(),
            "ignored unsupported X11 shaded state"
        );
    }

    fn unshade_request(&mut self, _xwm: XwmId, window: X11Surface) {
        trace!(
            window = window.window_id(),
            "ignored unsupported X11 unshaded state"
        );
    }

    fn resize_request(&mut self, _xwm: XwmId, window: X11Surface, button: u32, edge: ResizeEdge) {
        self.compositor
            .x11_resize_request(window.window_id(), button, edge);
    }

    fn move_request(&mut self, _xwm: XwmId, window: X11Surface, button: u32) {
        self.compositor.x11_move_request(window.window_id(), button);
    }

    fn disconnected(&mut self, xwm: XwmId) {
        warn!(?xwm, "XWayland XWM connection closed; removing X11 views");
        self.compositor.x11_disconnected();
        self.processes.replace_x11_display(None);
        self.xwayland.xwm_disconnected();
    }
}
