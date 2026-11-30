use smithay::{
    backend::input::InputTime,
    input::pointer::{CursorIcon, CursorImageStatus, Focus, GrabStartData, PointerGrab},
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    utils::{SERIAL_COUNTER, Serial},
};
use tracing::debug;

use crate::{
    desktop::{GrabKind, ResizeEdge},
    input::GrabRequest,
    shell::{PointerTarget, WindowGrabSource, WindowGrabStart},
};

use super::State;
use super::pointer_extensions::PointerSuspension;

mod pointer;
mod strip;
mod x11;

#[cfg(test)]
mod tests;

pub(in crate::protocol) use x11::resize_edge_from_x11;

pub(in crate::protocol) const BTN_LEFT: u32 = 0x110;
pub(in crate::protocol) const BTN_RIGHT: u32 = 0x111;

pub(in crate::protocol) struct WindowGrab {
    start_data: GrabStartData<State>,
    target: WindowGrabStart,
    surface: WlSurface,
    kind: GrabKind,
    forward_buttons: bool,
    point_map: WindowPointMap,
}

enum WindowPointMap {
    Desktop,
    Overview {
        anchor: smithay::utils::Point<f64, smithay::utils::Logical>,
    },
}

impl State {
    pub(in crate::protocol) fn strip_move_grab(&self) -> Option<smithay::utils::Serial> {
        self.pointer
            .with_grab(|serial, grab| {
                let grab = grab.as_any().downcast_ref::<WindowGrab>()?;
                (grab.kind == GrabKind::Move
                    && matches!(grab.point_map, WindowPointMap::Desktop)
                    && !matches!(grab.target, WindowGrabStart::TabPending { .. })
                    && grab.surface.is_alive()
                    && self.shell.window_is_dragged(grab.target.view_id()))
                .then_some(serial)
            })
            .flatten()
    }

    /// starts the interactive grab a mouse binding asked for
    pub(in crate::protocol) fn try_compositor_window_grab(
        &mut self,
        target: &PointerTarget,
        request: GrabRequest,
        button: u32,
        serial: Serial,
    ) -> bool {
        if self.is_session_locked() || self.pointer.is_grabbed() {
            return false;
        }
        let Some(kind) = self.compositor_grab_kind(target, request) else {
            return false;
        };
        let keep_aspect = matches!(
            request,
            GrabRequest::Resize {
                keep_aspect: true,
                ..
            }
        );
        self.start_compositor_grab(target, kind, keep_aspect, button, serial)
    }

    pub(in crate::protocol) fn start_overview_grab(
        &mut self,
        id: crate::desktop::ViewId,
        origin: smithay::utils::Point<f64, smithay::utils::Logical>,
        anchor: smithay::utils::Point<f64, smithay::utils::Logical>,
    ) -> bool {
        if self.is_session_locked() || self.pointer.is_grabbed() {
            return false;
        }
        let Some((target, surface)) = self.shell.begin_overview_move(id, anchor) else {
            debug!(?id, "overview move refused");
            return false;
        };
        let grab = WindowGrab {
            start_data: GrabStartData {
                focus: None,
                button: BTN_LEFT,
                location: origin,
            },
            target,
            surface,
            kind: GrabKind::Move,
            forward_buttons: false,
            point_map: WindowPointMap::Overview { anchor },
        };
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Grab, time);
        let pointer = self.pointer();
        pointer.set_grab(self, grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
        self.forget_border_resize_cursor();
        self.set_cursor_image(CursorImageStatus::Named(CursorIcon::Grabbing));
        self.input.arm_click_reveal(None);
        self.update_pointer_focus(time);
        self.request_redraw();
        debug!(?id, "started overview window grab");
        true
    }

    pub(in crate::protocol) fn start_tab_grab(
        &mut self,
        target: &PointerTarget,
        serial: Serial,
    ) -> bool {
        if self.is_session_locked() || self.pointer.is_grabbed() {
            return false;
        }
        self.start_compositor_grab(target, GrabKind::Move, false, BTN_LEFT, serial)
    }

    /// starts the resize a bare press on a window's border or on the gap
    /// beside it asked for
    pub(in crate::protocol) fn try_border_resize_grab(
        &mut self,
        target: &PointerTarget,
        edge: ResizeEdge,
        button: u32,
        serial: Serial,
    ) -> bool {
        if self.is_session_locked() || self.pointer.is_grabbed() {
            return false;
        }
        let started =
            self.start_compositor_grab(target, GrabKind::Resize(edge), false, button, serial);
        if !started {
            debug!(?edge, "declined a border resize this layout cannot make");
        }
        started
    }

    fn start_compositor_grab(
        &mut self,
        target: &PointerTarget,
        kind: GrabKind,
        keep_aspect: bool,
        button: u32,
        serial: Serial,
    ) -> bool {
        let change = self.shell.focus_toplevel(&target.focus_surface);
        self.apply_keyboard_focus(change);
        let pointer = self.input.pointer_location;
        let source = if target.tab.is_some() {
            WindowGrabSource::TabPress {
                pointer: (pointer.x, pointer.y),
            }
        } else {
            WindowGrabSource::Compositor {
                pointer: (pointer.x, pointer.y),
                keep_aspect,
            }
        };
        let Some(start) = self
            .shell
            .begin_window_grab(&target.focus_surface, kind, source)
        else {
            return false;
        };
        let kind = start.grab_kind(kind);
        let grab = WindowGrab {
            start_data: GrabStartData {
                focus: target
                    .surface
                    .clone()
                    .map(|surface| (surface.into(), target.location)),
                button,
                location: self.input.pointer_location,
            },
            target: start,
            surface: target.focus_surface.clone(),
            kind,
            forward_buttons: false,
            point_map: WindowPointMap::Desktop,
        };
        self.suspend_pointer_interactions(PointerSuspension::Grab, InputTime::now());
        let pointer = self.pointer.clone();
        pointer.set_grab(self, grab, serial, Focus::Clear);
        // the grab owns the cursor now, so the hover shape is no longer ours
        self.forget_border_resize_cursor();
        self.set_cursor_image(CursorImageStatus::Named(cursor_for_grab(kind)));
        self.redraw_requested = true;
        // a grab owns every button until it ends, so no held press reveals
        self.input.arm_click_reveal(None);
        debug!(button, ?kind, "started compositor window grab");
        true
    }

    pub(in crate::protocol) fn try_client_window_grab(
        &mut self,
        surface: &WlSurface,
        serial: Serial,
        requested: GrabKind,
    ) {
        if self.is_session_locked() {
            debug!(
                surface = ?surface.id(),
                ?serial,
                "denied window grab while the session is locked"
            );
            return;
        }
        let pointer = self.pointer.clone();
        let Some(start_data) = pointer
            .grab_start_data()
            .filter(|_| pointer.has_grab(serial))
        else {
            debug!(
                surface = ?surface.id(),
                ?serial,
                "denied window grab without matching input grab"
            );
            return;
        };
        let valid_focus = start_data
            .focus
            .as_ref()
            .and_then(|(focus, _)| focus.wl_surface_owned())
            .is_some_and(|focus| focus.id().same_client_as(&surface.id()));
        if !valid_focus || !self.shell.is_focused_toplevel(surface) {
            debug!(
                surface = ?surface.id(),
                ?serial,
                "denied unfocused window grab"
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
            point_map: WindowPointMap::Desktop,
        };
        self.suspend_pointer_interactions(PointerSuspension::Grab, InputTime::now());
        pointer.set_grab(self, grab, serial, Focus::Clear);
        self.forget_border_resize_cursor();
        self.set_cursor_image(CursorImageStatus::Named(cursor_for_grab(requested)));
        self.redraw_requested = true;
        // the press this grab was asked for read as a click until now
        self.input.arm_click_reveal(None);
        debug!(
            surface = ?surface.id(),
            ?serial,
            ?requested,
            "accepted client window grab"
        );
    }

    pub(in crate::protocol) fn refresh_overview_grab_target(&mut self) {
        let pointer = self.pointer.clone();
        let changed = pointer
            .with_grab(|_, grab| {
                grab.as_any()
                    .downcast_ref::<WindowGrab>()
                    .is_some_and(|grab| self.shell.refresh_overview_drop_target(&grab.target))
            })
            .unwrap_or(false);
        if changed {
            self.request_redraw();
        }
    }

    pub(in crate::protocol) fn window_grab_active(&self) -> bool {
        self.pointer
            .with_grab(|_, grab| {
                grab.as_any().is::<WindowGrab>() || grab.as_any().is::<strip::StripPanGrab>()
            })
            .unwrap_or(false)
    }

    pub(crate) fn cancel_window_grab(&mut self) {
        self.cancel_pointer_grab_matching(|_, grab| {
            grab.as_any().is::<WindowGrab>() || grab.as_any().is::<strip::StripPanGrab>()
        });
    }

    pub(in crate::protocol) fn cancel_window_grab_for_surface(&mut self, surface: &WlSurface) {
        self.cancel_window_grab_matching(|grab| grab.surface == *surface);
    }

    pub(in crate::protocol) fn cancel_window_grab_for_dead_surface(&mut self) {
        self.cancel_window_grab_matching(|grab| !grab.surface.is_alive());
    }

    fn cancel_window_grab_matching(&mut self, predicate: impl FnOnce(&WindowGrab) -> bool) {
        self.cancel_pointer_grab_matching(|_, grab| {
            grab.as_any()
                .downcast_ref::<WindowGrab>()
                .is_some_and(predicate)
        });
    }

    pub(crate) fn cancel_strip_pan(&mut self) {
        self.cancel_pointer_grab_matching(|_, grab| grab.as_any().is::<strip::StripPanGrab>());
    }

    pub(crate) fn cancel_unpowered_strip_pan(&mut self) {
        self.cancel_pointer_grab_matching(|state, grab| {
            grab.as_any()
                .downcast_ref::<strip::StripPanGrab>()
                .is_some_and(|grab| !state.output_is_powered(&grab.output))
        });
    }

    fn cancel_pointer_grab_matching(
        &mut self,
        predicate: impl FnOnce(&Self, &dyn PointerGrab<State>) -> bool,
    ) {
        let pointer = self.pointer.clone();
        let active = pointer
            .with_grab(|_, grab| predicate(self, grab).then(|| grab.as_any().is::<WindowGrab>()))
            .flatten();
        if let Some(window_grab) = active {
            self.window_grab_cancelled = window_grab;
            let time = InputTime::now();
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), time);
            self.window_grab_ended = false;
            self.resume_pointer_interactions(PointerSuspension::Grab, time);
        }
    }

    pub(in crate::protocol) fn finish_window_grab_pointer_repair(&mut self, time: InputTime) {
        if std::mem::take(&mut self.window_grab_ended) {
            self.update_pointer_focus(time);
            if !self.pointer.is_grabbed() {
                self.resume_pointer_interactions(PointerSuspension::Grab, time);
            }
            self.redraw_requested = true;
        }
    }

    fn compositor_grab_kind(
        &self,
        target: &PointerTarget,
        request: GrabRequest,
    ) -> Option<GrabKind> {
        match request {
            GrabRequest::Move => Some(GrabKind::Move),
            GrabRequest::PanStrip => None,
            GrabRequest::Resize { mode, .. } => {
                let (geometry, floating) =
                    self.shell.grab_target_for_surface(&target.focus_surface)?;
                let pointer = (self.input.pointer_location.x, self.input.pointer_location.y);
                Some(GrabKind::Resize(ResizeEdge::for_binding(
                    geometry, pointer, floating, mode,
                )))
            }
        }
    }
}

fn cursor_for_grab(kind: GrabKind) -> CursorIcon {
    match kind {
        GrabKind::Move => CursorIcon::Grabbing,
        GrabKind::Resize(edge) => cursor_for_resize(edge),
    }
}

pub(in crate::protocol) fn cursor_for_resize(edge: ResizeEdge) -> CursorIcon {
    match (edge.left, edge.right, edge.top, edge.bottom) {
        (true, false, true, false) => CursorIcon::NwResize,
        (false, true, true, false) => CursorIcon::NeResize,
        (true, false, false, true) => CursorIcon::SwResize,
        (false, true, false, true) => CursorIcon::SeResize,
        (true, false, false, false) => CursorIcon::WResize,
        (false, true, false, false) => CursorIcon::EResize,
        (false, false, true, false) => CursorIcon::NResize,
        (false, false, false, true) => CursorIcon::SResize,
        _ => CursorIcon::Default,
    }
}

pub(in crate::protocol) fn resize_edge_from_xdg(
    edge: xdg_toplevel::ResizeEdge,
) -> Option<ResizeEdge> {
    use xdg_toplevel::ResizeEdge as XdgEdge;

    let edge = match edge {
        XdgEdge::Top => ResizeEdge::new(false, false, true, false),
        XdgEdge::Bottom => ResizeEdge::new(false, false, false, true),
        XdgEdge::Left => ResizeEdge::new(true, false, false, false),
        XdgEdge::TopLeft => ResizeEdge::new(true, false, true, false),
        XdgEdge::BottomLeft => ResizeEdge::new(true, false, false, true),
        XdgEdge::Right => ResizeEdge::new(false, true, false, false),
        XdgEdge::TopRight => ResizeEdge::new(false, true, true, false),
        XdgEdge::BottomRight => ResizeEdge::new(false, true, false, true),
        XdgEdge::None => return None,
        _ => return None,
    };
    edge.is_valid().then_some(edge)
}
