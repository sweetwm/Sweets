use smithay::backend::input::InputTime;

use std::sync::Mutex;

use smithay::{
    backend::input::{Axis, AxisSource, ButtonState},
    input::{Seat, pointer::AxisFrame},
    output::Output,
    reexports::{
        wayland_protocols_wlr::virtual_pointer::v1::server::{
            zwlr_virtual_pointer_manager_v1::{self, ZwlrVirtualPointerManagerV1},
            zwlr_virtual_pointer_v1::{self, ZwlrVirtualPointerV1},
        },
        wayland_server::{
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
            backend::ClientId, protocol::wl_pointer,
        },
    },
    utils::{Logical, Point},
};
use tracing::{debug, trace, warn};

use super::{State, VIRTUAL_POINTER_LIMIT, VirtualPointerGlobalData};
use crate::input::PointerButtonSource;
use crate::protocol::unhandled;

pub(in crate::protocol) const PROTOCOL_VERSION: u32 = 2;

#[derive(Debug)]
pub(in crate::protocol) struct VirtualPointerUserData {
    output_name: Option<String>,
    axis_frame: Mutex<Option<AxisFrame>>,
}

impl VirtualPointerUserData {
    fn update_axis(&self, time: Option<u32>, update: impl FnOnce(AxisFrame) -> AxisFrame) {
        let Ok(mut pending) = self.axis_frame.lock() else {
            return;
        };
        let mut frame = pending.take().unwrap_or_else(|| {
            AxisFrame::new(
                time.map(InputTime::from_millis)
                    .unwrap_or_else(InputTime::now),
            )
        });
        if let Some(time) = time {
            frame.time = InputTime::from_millis(time);
        }
        *pending = Some(update(frame));
    }

    fn take_axis(&self) -> Option<AxisFrame> {
        self.axis_frame.lock().ok()?.take()
    }
}

impl GlobalDispatch<ZwlrVirtualPointerManagerV1, VirtualPointerGlobalData> for State {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrVirtualPointerManagerV1>,
        _global_data: &VirtualPointerGlobalData,
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }

    fn can_view(client: Client, global_data: &VirtualPointerGlobalData) -> bool {
        (global_data.filter)(&client)
    }
}

impl Dispatch<ZwlrVirtualPointerManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZwlrVirtualPointerManagerV1,
        request: zwlr_virtual_pointer_manager_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let (id, seat, output_name) = match request {
            zwlr_virtual_pointer_manager_v1::Request::CreateVirtualPointer { seat, id } => {
                (id, seat, None)
            }
            zwlr_virtual_pointer_manager_v1::Request::CreateVirtualPointerWithOutput {
                seat,
                output,
                id,
            } => (
                id,
                seat,
                output
                    .as_ref()
                    .and_then(Output::from_resource)
                    .map(|output| output.name()),
            ),
            zwlr_virtual_pointer_manager_v1::Request::Destroy => return,
            _ => {
                unhandled::request(resource);
                return;
            }
        };

        let requested_seat = seat.as_ref().and_then(Seat::<State>::from_resource);
        if seat.is_some() && requested_seat.as_ref() != Some(&state.seat) {
            warn!("disconnecting a virtual-pointer client that requested an unmanaged seat");
            resource.post_error(0_u32, "virtual pointer requested an unmanaged seat");
            return;
        }
        if !state.virtual_pointer.reserve() {
            warn!("disconnecting a virtual-pointer client that exceeded the device limit");
            resource.post_error(
                0_u32,
                format!("Sweets permits at most {VIRTUAL_POINTER_LIMIT} virtual pointers"),
            );
            return;
        }

        data_init.init(
            id,
            VirtualPointerUserData {
                output_name,
                axis_frame: Mutex::new(None),
            },
        );
        debug!(
            active = state.virtual_pointer.devices.active(),
            "created a trusted virtual pointer"
        );
    }
}

impl Dispatch<ZwlrVirtualPointerV1, VirtualPointerUserData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZwlrVirtualPointerV1,
        request: zwlr_virtual_pointer_v1::Request,
        data: &VirtualPointerUserData,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        if state.is_session_locked()
            && !matches!(request, zwlr_virtual_pointer_v1::Request::Destroy)
        {
            let _ = data.take_axis();
            trace!("suppressed virtual-pointer input while the session is locked");
            return;
        }
        match request {
            zwlr_virtual_pointer_v1::Request::Motion { time, dx, dy } => {
                state.virtual_pointer_motion(Point::from((dx, dy)), time);
            }
            zwlr_virtual_pointer_v1::Request::MotionAbsolute {
                time,
                x,
                y,
                x_extent,
                y_extent,
            } => {
                if x_extent == 0 || y_extent == 0 {
                    resource.post_error(0_u32, "virtual pointer absolute extents must be non-zero");
                    return;
                }
                state.virtual_pointer_motion_absolute(
                    data.output_name.as_deref(),
                    Point::<f64, Logical>::from((
                        f64::from(x) / f64::from(x_extent),
                        f64::from(y) / f64::from(y_extent),
                    )),
                    time,
                );
            }
            zwlr_virtual_pointer_v1::Request::Button {
                time,
                button,
                state: button_state,
            } => {
                let button_state = match button_state {
                    WEnum::Value(wl_pointer::ButtonState::Pressed) => ButtonState::Pressed,
                    WEnum::Value(wl_pointer::ButtonState::Released) => ButtonState::Released,
                    _ => {
                        resource.post_error(0_u32, "invalid virtual pointer button state");
                        return;
                    }
                };
                state.virtual_pointer_button(resource.id(), button, button_state, time);
            }
            zwlr_virtual_pointer_v1::Request::Axis { time, axis, value } => {
                let Some(axis) = protocol_axis(resource, axis) else {
                    return;
                };
                data.update_axis(Some(time), |frame| frame.value(axis, value));
            }
            zwlr_virtual_pointer_v1::Request::Frame => {
                if let Some(frame) = data.take_axis() {
                    state.virtual_pointer_axis(frame);
                }
            }
            zwlr_virtual_pointer_v1::Request::AxisSource { axis_source } => {
                let source = match axis_source {
                    WEnum::Value(wl_pointer::AxisSource::Wheel) => AxisSource::Wheel,
                    WEnum::Value(wl_pointer::AxisSource::Finger) => AxisSource::Finger,
                    WEnum::Value(wl_pointer::AxisSource::Continuous) => AxisSource::Continuous,
                    WEnum::Value(wl_pointer::AxisSource::WheelTilt) => AxisSource::WheelTilt,
                    _ => {
                        resource.post_error(
                            zwlr_virtual_pointer_v1::Error::InvalidAxisSource,
                            "invalid virtual pointer axis source",
                        );
                        return;
                    }
                };
                data.update_axis(None, |frame| frame.source(source));
            }
            zwlr_virtual_pointer_v1::Request::AxisStop { time, axis } => {
                let Some(axis) = protocol_axis(resource, axis) else {
                    return;
                };
                data.update_axis(Some(time), |frame| frame.stop(axis));
            }
            zwlr_virtual_pointer_v1::Request::AxisDiscrete {
                time,
                axis,
                value,
                discrete,
            } => {
                let Some(axis) = protocol_axis(resource, axis) else {
                    return;
                };
                data.update_axis(Some(time), |frame| {
                    frame
                        .value(axis, value)
                        .v120(axis, discrete.saturating_mul(120))
                });
            }
            zwlr_virtual_pointer_v1::Request::Destroy => {}
            _ => unhandled::request(resource),
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        resource: &ZwlrVirtualPointerV1,
        _data: &VirtualPointerUserData,
    ) {
        let source = PointerButtonSource::Virtual(resource.id());
        if state.input.pointer_buttons_from(&source).is_empty() {
            state.virtual_pointer.release();
        } else {
            // Retire held buttons once Wayland has finished disconnecting clients.
            state.virtual_pointer.retired.push(source);
        }
        debug!(
            active = state.virtual_pointer.devices.active(),
            "removed a trusted virtual pointer"
        );
    }
}

fn protocol_axis(resource: &ZwlrVirtualPointerV1, axis: WEnum<wl_pointer::Axis>) -> Option<Axis> {
    match axis {
        WEnum::Value(wl_pointer::Axis::VerticalScroll) => Some(Axis::Vertical),
        WEnum::Value(wl_pointer::Axis::HorizontalScroll) => Some(Axis::Horizontal),
        _ => {
            resource.post_error(
                zwlr_virtual_pointer_v1::Error::InvalidAxis,
                "invalid virtual pointer axis",
            );
            None
        }
    }
}
