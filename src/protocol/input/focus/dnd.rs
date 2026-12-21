use smithay::backend::input::InputTime;

use std::sync::Arc;

use smithay::{
    input::{
        Seat,
        dnd::{DndFocus, OfferData, Source},
    },
    reexports::wayland_server::DisplayHandle,
    utils::{Logical, Point, Serial},
    wayland::selection::data_device::WlOfferData,
    xwayland::xwm::XwmOfferData,
};

use super::KeyboardFocusTarget;
use crate::protocol::State;

pub(crate) enum FocusOfferData<S: Source> {
    Wayland(WlOfferData<S>),
    X11(XwmOfferData<S>),
}

impl<S: Source> OfferData for FocusOfferData<S> {
    fn disable(&self) {
        match self {
            Self::Wayland(offer) => offer.disable(),
            Self::X11(offer) => offer.disable(),
        }
    }

    fn drop(&self) {
        match self {
            Self::Wayland(offer) => offer.drop(),
            Self::X11(offer) => offer.drop(),
        }
    }

    fn validated(&self) -> bool {
        match self {
            Self::Wayland(offer) => offer.validated(),
            Self::X11(offer) => offer.validated(),
        }
    }
}

impl DndFocus<State> for KeyboardFocusTarget {
    type OfferData<S: Source> = FocusOfferData<S>;

    fn enter<S: Source>(
        &self,
        state: &mut State,
        display: &DisplayHandle,
        source: Arc<S>,
        seat: &Seat<State>,
        location: Point<f64, Logical>,
        serial: &Serial,
    ) -> Option<Self::OfferData<S>> {
        match self {
            Self::Wayland(surface) => {
                DndFocus::enter(surface, state, display, source, seat, location, serial)
                    .map(FocusOfferData::Wayland)
            }
            Self::X11 { window, .. } => DndFocus::enter(
                window.as_ref(),
                state,
                display,
                source,
                seat,
                location,
                serial,
            )
            .map(FocusOfferData::X11),
        }
    }

    fn motion<S: Source>(
        &self,
        state: &mut State,
        offer: Option<&mut Self::OfferData<S>>,
        seat: &Seat<State>,
        location: Point<f64, Logical>,
        time: InputTime,
    ) {
        match (self, offer) {
            (Self::Wayland(surface), Some(FocusOfferData::Wayland(offer))) => {
                DndFocus::motion(surface, state, Some(offer), seat, location, time)
            }
            (Self::X11 { window, .. }, Some(FocusOfferData::X11(offer))) => {
                DndFocus::motion(window.as_ref(), state, Some(offer), seat, location, time)
            }
            (Self::Wayland(surface), None) => {
                DndFocus::motion::<S>(surface, state, None, seat, location, time)
            }
            (Self::X11 { window, .. }, None) => {
                DndFocus::motion::<S>(window.as_ref(), state, None, seat, location, time)
            }
            _ => {}
        }
    }

    fn leave<S: Source>(
        &self,
        state: &mut State,
        offer: Option<&mut Self::OfferData<S>>,
        seat: &Seat<State>,
    ) {
        match (self, offer) {
            (Self::Wayland(surface), Some(FocusOfferData::Wayland(offer))) => {
                DndFocus::leave(surface, state, Some(offer), seat)
            }
            (Self::X11 { window, .. }, Some(FocusOfferData::X11(offer))) => {
                DndFocus::leave(window.as_ref(), state, Some(offer), seat)
            }
            (Self::Wayland(surface), None) => DndFocus::leave::<S>(surface, state, None, seat),
            (Self::X11 { window, .. }, None) => {
                DndFocus::leave::<S>(window.as_ref(), state, None, seat)
            }
            _ => {}
        }
    }

    fn drop<S: Source>(
        &self,
        state: &mut State,
        offer: Option<&mut Self::OfferData<S>>,
        seat: &Seat<State>,
    ) {
        match (self, offer) {
            (Self::Wayland(surface), Some(FocusOfferData::Wayland(offer))) => {
                DndFocus::drop(surface, state, Some(offer), seat)
            }
            (Self::X11 { window, .. }, Some(FocusOfferData::X11(offer))) => {
                DndFocus::drop(window.as_ref(), state, Some(offer), seat)
            }
            (Self::Wayland(surface), None) => DndFocus::drop::<S>(surface, state, None, seat),
            (Self::X11 { window, .. }, None) => {
                DndFocus::drop::<S>(window.as_ref(), state, None, seat)
            }
            _ => {}
        }
    }
}
