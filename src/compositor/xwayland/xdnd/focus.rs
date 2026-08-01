mod targets;

use std::sync::Arc;

use smithay::{
    input::{
        Seat,
        dnd::{DndFocus, OfferData, Source},
    },
    reexports::wayland_server::{DisplayHandle, protocol::wl_surface::WlSurface},
    utils::{Logical, Point, Serial},
    xwayland::X11Surface,
};

use crate::protocol::{KeyboardFocusTarget, State};

use super::super::RuntimeState;

pub(crate) enum BridgeOffer<S: Source> {
    Wayland(<WlSurface as DndFocus<State>>::OfferData<S>),
    X11(<X11Surface as DndFocus<RuntimeState>>::OfferData<S>),
}

impl<S: Source> OfferData for BridgeOffer<S> {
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

impl DndFocus<RuntimeState> for KeyboardFocusTarget {
    type OfferData<S: Source> = BridgeOffer<S>;

    fn enter<S: Source>(
        &self,
        data: &mut RuntimeState,
        display: &DisplayHandle,
        source: Arc<S>,
        seat: &Seat<RuntimeState>,
        location: Point<f64, Logical>,
        serial: &Serial,
    ) -> Option<Self::OfferData<S>> {
        match self {
            Self::Wayland(surface) => {
                let protocol_seat = data.compositor.seat().clone();
                DndFocus::enter(
                    surface,
                    &mut data.compositor,
                    display,
                    source,
                    &protocol_seat,
                    location,
                    serial,
                )
                .map(BridgeOffer::Wayland)
            }
            Self::X11(surface) => DndFocus::enter(
                surface.as_ref(),
                data,
                display,
                source,
                seat,
                location,
                serial,
            )
            .map(BridgeOffer::X11),
        }
    }

    fn motion<S: Source>(
        &self,
        data: &mut RuntimeState,
        offer: Option<&mut Self::OfferData<S>>,
        seat: &Seat<RuntimeState>,
        location: Point<f64, Logical>,
        time: u32,
    ) {
        match (self, offer) {
            (Self::Wayland(surface), Some(BridgeOffer::Wayland(offer))) => {
                let protocol_seat = data.compositor.seat().clone();
                DndFocus::motion(
                    surface,
                    &mut data.compositor,
                    Some(offer),
                    &protocol_seat,
                    location,
                    time,
                );
            }
            (Self::Wayland(surface), None) => {
                let protocol_seat = data.compositor.seat().clone();
                DndFocus::motion::<S>(
                    surface,
                    &mut data.compositor,
                    None,
                    &protocol_seat,
                    location,
                    time,
                );
            }
            (Self::X11(surface), Some(BridgeOffer::X11(offer))) => {
                DndFocus::motion(surface.as_ref(), data, Some(offer), seat, location, time);
            }
            (Self::X11(surface), None) => {
                DndFocus::motion::<S>(surface.as_ref(), data, None, seat, location, time);
            }
            _ => {}
        }
    }

    fn leave<S: Source>(
        &self,
        data: &mut RuntimeState,
        offer: Option<&mut Self::OfferData<S>>,
        seat: &Seat<RuntimeState>,
    ) {
        match (self, offer) {
            (Self::Wayland(surface), Some(BridgeOffer::Wayland(offer))) => {
                let protocol_seat = data.compositor.seat().clone();
                DndFocus::leave(surface, &mut data.compositor, Some(offer), &protocol_seat);
            }
            (Self::Wayland(surface), None) => {
                let protocol_seat = data.compositor.seat().clone();
                DndFocus::leave::<S>(surface, &mut data.compositor, None, &protocol_seat);
            }
            (Self::X11(surface), Some(BridgeOffer::X11(offer))) => {
                DndFocus::leave(surface.as_ref(), data, Some(offer), seat);
            }
            (Self::X11(surface), None) => DndFocus::leave::<S>(surface.as_ref(), data, None, seat),
            _ => {}
        }
    }

    fn drop<S: Source>(
        &self,
        data: &mut RuntimeState,
        offer: Option<&mut Self::OfferData<S>>,
        seat: &Seat<RuntimeState>,
    ) {
        match (self, offer) {
            (Self::Wayland(surface), Some(BridgeOffer::Wayland(offer))) => {
                let protocol_seat = data.compositor.seat().clone();
                DndFocus::drop(surface, &mut data.compositor, Some(offer), &protocol_seat);
            }
            (Self::Wayland(surface), None) => {
                let protocol_seat = data.compositor.seat().clone();
                DndFocus::drop::<S>(surface, &mut data.compositor, None, &protocol_seat);
            }
            (Self::X11(surface), Some(BridgeOffer::X11(offer))) => {
                DndFocus::drop(surface.as_ref(), data, Some(offer), seat);
            }
            (Self::X11(surface), None) => DndFocus::drop::<S>(surface.as_ref(), data, None, seat),
            _ => {}
        }
    }
}
