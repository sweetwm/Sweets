use smithay::backend::input::InputTime;

use std::borrow::Cow;

mod dnd;

use smithay::{
    backend::input::KeyState,
    desktop::PopupKind,
    input::{
        Seat,
        keyboard::{KeyboardTarget, KeysymHandle, ModifiersState},
        pointer::{
            AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent,
            GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent,
            GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, MotionEvent,
            PointerTarget, RelativeMotionEvent,
        },
        touch::{
            DownEvent, FrameMarker, MotionEvent as TouchMotionEvent, OrientationEvent, ShapeEvent,
            TouchTarget, UpEvent,
        },
    },
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{IsAlive, Serial},
    wayland::seat::WaylandFocus,
    xwayland::X11Surface,
};

use super::State;

/// a keyboard target that preserves X11 ICCCM focus delivery while sharing
/// sweets' one logical seat with native Wayland clients.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum KeyboardFocusTarget {
    Wayland(WlSurface),
    X11 {
        window: Box<X11Surface>,
        legacy_pointer_surface: Option<WlSurface>,
    },
}

impl KeyboardFocusTarget {
    pub(crate) fn wayland(surface: WlSurface) -> Self {
        Self::Wayland(surface)
    }

    pub(crate) fn x11(surface: X11Surface) -> Self {
        Self::X11 {
            window: Box::new(surface),
            legacy_pointer_surface: None,
        }
    }

    pub(super) fn x11_pointer(window: X11Surface, hit: WlSurface) -> Self {
        // Smithay only fills in its Wayland root for serial association.
        let legacy_pointer_surface = window.wl_surface().is_none().then_some(hit);
        Self::X11 {
            window: Box::new(window),
            legacy_pointer_surface,
        }
    }

    pub(crate) fn wl_surface_owned(&self) -> Option<WlSurface> {
        self.wl_surface().map(Cow::into_owned)
    }

    pub(crate) fn surface_id(
        &self,
    ) -> Option<smithay::reexports::wayland_server::backend::ObjectId> {
        self.wl_surface().map(|surface| surface.id())
    }

    pub(crate) fn xwm_id(&self) -> Option<smithay::xwayland::xwm::XwmId> {
        match self {
            Self::Wayland(_) => None,
            Self::X11 { window, .. } => window.xwm_id(),
        }
    }
}

impl IsAlive for KeyboardFocusTarget {
    fn alive(&self) -> bool {
        match self {
            Self::Wayland(surface) => surface.alive(),
            Self::X11 {
                window,
                legacy_pointer_surface,
            } => window.alive() && legacy_pointer_surface.as_ref().is_none_or(IsAlive::alive),
        }
    }
}

impl WaylandFocus for KeyboardFocusTarget {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        match self {
            Self::Wayland(surface) => surface.wl_surface(),
            Self::X11 {
                window,
                legacy_pointer_surface,
            } => legacy_pointer_surface
                .as_ref()
                .map(Cow::Borrowed)
                .or_else(|| window.wl_surface().map(Cow::Owned)),
        }
    }
}

impl KeyboardTarget<State> for KeyboardFocusTarget {
    fn enter(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        keys: Vec<KeysymHandle<'_>>,
        serial: Serial,
    ) {
        match self {
            Self::Wayland(surface) => KeyboardTarget::enter(surface, seat, state, keys, serial),
            Self::X11 { window, .. } => {
                KeyboardTarget::enter(window.as_ref(), seat, state, keys, serial)
            }
        }
    }

    fn leave(&self, seat: &Seat<State>, state: &mut State, serial: Serial) {
        match self {
            Self::Wayland(surface) => KeyboardTarget::leave(surface, seat, state, serial),
            Self::X11 { window, .. } => KeyboardTarget::leave(window.as_ref(), seat, state, serial),
        }
    }

    fn key(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        key: KeysymHandle<'_>,
        key_state: KeyState,
        serial: Serial,
        time: InputTime,
    ) {
        match self {
            Self::Wayland(surface) => {
                KeyboardTarget::key(surface, seat, state, key, key_state, serial, time)
            }
            Self::X11 { window, .. } => {
                KeyboardTarget::key(window.as_ref(), seat, state, key, key_state, serial, time)
            }
        }
    }

    fn key_repeat(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        key: KeysymHandle<'_>,
        serial: Serial,
        time: InputTime,
    ) {
        match self {
            Self::Wayland(surface) => {
                KeyboardTarget::key_repeat(surface, seat, state, key, serial, time)
            }
            Self::X11 { window, .. } => {
                KeyboardTarget::key_repeat(window.as_ref(), seat, state, key, serial, time)
            }
        }
    }

    fn modifiers(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        modifiers: ModifiersState,
        serial: Serial,
    ) {
        match self {
            Self::Wayland(surface) => {
                KeyboardTarget::modifiers(surface, seat, state, modifiers, serial)
            }
            Self::X11 { window, .. } => {
                KeyboardTarget::modifiers(window.as_ref(), seat, state, modifiers, serial)
            }
        }
    }
}

impl From<WlSurface> for KeyboardFocusTarget {
    fn from(surface: WlSurface) -> Self {
        Self::Wayland(surface)
    }
}

impl From<PopupKind> for KeyboardFocusTarget {
    fn from(popup: PopupKind) -> Self {
        Self::Wayland(WlSurface::from(popup))
    }
}

macro_rules! delegate_pointer {
    ($self:ident, $method:ident($($arg:ident),*)) => {
        match $self {
            KeyboardFocusTarget::Wayland(surface) | KeyboardFocusTarget::X11 {
                legacy_pointer_surface: Some(surface),
                ..
            } => PointerTarget::$method(surface, $($arg),*),
            KeyboardFocusTarget::X11 { window, .. } => PointerTarget::$method(window.as_ref(), $($arg),*),
        }
    };
}

impl PointerTarget<State> for KeyboardFocusTarget {
    fn enter(&self, seat: &Seat<State>, state: &mut State, event: &MotionEvent) {
        delegate_pointer!(self, enter(seat, state, event));
        if let Self::Wayland(surface) = self {
            state
                .input
                .record_pointer_enter_serial(event.serial, surface.id());
        }
    }

    fn motion(&self, seat: &Seat<State>, state: &mut State, event: &MotionEvent) {
        delegate_pointer!(self, motion(seat, state, event));
    }

    fn relative_motion(&self, seat: &Seat<State>, state: &mut State, event: &RelativeMotionEvent) {
        delegate_pointer!(self, relative_motion(seat, state, event));
    }

    fn button(&self, seat: &Seat<State>, state: &mut State, event: &ButtonEvent) {
        if state.input.button_is_suppressed(event.button) {
            return;
        }
        delegate_pointer!(self, button(seat, state, event));
    }

    fn axis(&self, seat: &Seat<State>, state: &mut State, frame: AxisFrame) {
        delegate_pointer!(self, axis(seat, state, frame));
    }

    fn frame(&self, seat: &Seat<State>, state: &mut State) {
        delegate_pointer!(self, frame(seat, state));
    }

    fn gesture_swipe_begin(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        event: &GestureSwipeBeginEvent,
    ) {
        delegate_pointer!(self, gesture_swipe_begin(seat, state, event));
    }

    fn gesture_swipe_update(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        event: &GestureSwipeUpdateEvent,
    ) {
        delegate_pointer!(self, gesture_swipe_update(seat, state, event));
    }

    fn gesture_swipe_end(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        event: &GestureSwipeEndEvent,
    ) {
        delegate_pointer!(self, gesture_swipe_end(seat, state, event));
    }

    fn gesture_pinch_begin(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        event: &GesturePinchBeginEvent,
    ) {
        delegate_pointer!(self, gesture_pinch_begin(seat, state, event));
    }

    fn gesture_pinch_update(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        event: &GesturePinchUpdateEvent,
    ) {
        delegate_pointer!(self, gesture_pinch_update(seat, state, event));
    }

    fn gesture_pinch_end(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        event: &GesturePinchEndEvent,
    ) {
        delegate_pointer!(self, gesture_pinch_end(seat, state, event));
    }

    fn gesture_hold_begin(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        event: &GestureHoldBeginEvent,
    ) {
        delegate_pointer!(self, gesture_hold_begin(seat, state, event));
    }

    fn gesture_hold_end(&self, seat: &Seat<State>, state: &mut State, event: &GestureHoldEndEvent) {
        delegate_pointer!(self, gesture_hold_end(seat, state, event));
    }

    fn leave(&self, seat: &Seat<State>, state: &mut State, serial: Serial, time: InputTime) {
        delegate_pointer!(self, leave(seat, state, serial, time));
    }
}

macro_rules! delegate_touch {
    ($self:ident, $method:ident($($arg:ident),*)) => {
        match $self {
            KeyboardFocusTarget::Wayland(surface) => TouchTarget::$method(surface, $($arg),*),
            KeyboardFocusTarget::X11 { window, .. } => TouchTarget::$method(window.as_ref(), $($arg),*),
        }
    };
}

impl TouchTarget<State> for KeyboardFocusTarget {
    fn down(&self, seat: &Seat<State>, state: &mut State, event: &DownEvent) {
        delegate_touch!(self, down(seat, state, event));
    }

    fn up(&self, seat: &Seat<State>, state: &mut State, event: &UpEvent) {
        delegate_touch!(self, up(seat, state, event));
    }

    fn motion(&self, seat: &Seat<State>, state: &mut State, event: &TouchMotionEvent) {
        delegate_touch!(self, motion(seat, state, event));
    }

    fn frame(&self, seat: &Seat<State>, state: &mut State, marker: FrameMarker) {
        delegate_touch!(self, frame(seat, state, marker));
    }

    fn cancel(&self, seat: &Seat<State>, state: &mut State, marker: FrameMarker) {
        delegate_touch!(self, cancel(seat, state, marker));
    }

    fn shape(&self, seat: &Seat<State>, state: &mut State, event: &ShapeEvent) {
        delegate_touch!(self, shape(seat, state, event));
    }

    fn orientation(&self, seat: &Seat<State>, state: &mut State, event: &OrientationEvent) {
        delegate_touch!(self, orientation(seat, state, event));
    }

    fn last_frame(&self, seat: &Seat<State>, state: &mut State) -> Option<FrameMarker> {
        delegate_touch!(self, last_frame(seat, state))
    }
}
