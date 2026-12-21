use smithay::{
    backend::input::{ButtonState, InputTime},
    input::pointer::AxisFrame,
    reexports::{
        wayland_protocols_wlr::virtual_pointer::v1::server::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
        wayland_server::{Client, DisplayHandle, backend::ObjectId},
    },
    utils::{Logical, Point, Rectangle},
};

use super::{State, security, virtual_input::ResourceQuota};
use crate::input::{InputOrigin, PointerButtonSource};

mod dispatch;

const VIRTUAL_POINTER_LIMIT: usize = 16;

pub(in crate::protocol) struct VirtualPointerState {
    devices: ResourceQuota,
    retired: Vec<PointerButtonSource>,
}

pub(in crate::protocol) struct VirtualPointerGlobalData {
    filter: Box<dyn for<'client> Fn(&'client Client) -> bool + Send + Sync>,
}

impl VirtualPointerState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<State, ZwlrVirtualPointerManagerV1, VirtualPointerGlobalData>(
            dispatch::PROTOCOL_VERSION,
            VirtualPointerGlobalData {
                filter: Box::new(|client: &Client| {
                    security::client_may_use(
                        client,
                        sweets_config::PermissionProtocol::VirtualInput,
                    )
                }),
            },
        );
        Self {
            devices: ResourceQuota::new(VIRTUAL_POINTER_LIMIT),
            retired: Vec::new(),
        }
    }

    fn reserve(&mut self) -> bool {
        self.devices.reserve()
    }

    fn release(&mut self) {
        self.devices.release();
    }
}

impl State {
    pub(in crate::protocol) fn finish_virtual_pointer_retirements(&mut self) {
        for source in std::mem::take(&mut self.virtual_pointer.retired) {
            self.virtual_pointer.release();
            self.retire_pointer_buttons(&source);
        }
    }

    fn virtual_pointer_motion(&mut self, delta: Point<f64, Logical>, time: u32) {
        if !self.accept_virtual_input() {
            return;
        }
        self.pointer_motion_relative(
            delta,
            delta,
            InputTime::from_millis(time),
            InputOrigin::VirtualPointer,
        );
    }

    fn virtual_pointer_motion_absolute(
        &mut self,
        output_name: Option<&str>,
        normalized: Point<f64, Logical>,
        time: u32,
    ) {
        if !self.accept_virtual_input() {
            return;
        }
        let Some(location) = self.virtual_pointer_absolute_location(output_name, normalized) else {
            return;
        };
        self.pointer_motion_absolute(
            location,
            InputTime::from_millis(time),
            InputOrigin::VirtualPointer,
        );
    }

    fn virtual_pointer_button(
        &mut self,
        resource: ObjectId,
        button: u32,
        state: ButtonState,
        time: u32,
    ) {
        if !self.accept_virtual_input() {
            return;
        }
        // a virtual pointer has always been able to start the interactive
        // grabs, so a binding it matches is queued rather than discarded. The
        // protocol is already restricted to unrestricted clients
        if let Some(dispatched) = self.pointer_button(
            button,
            state,
            InputTime::from_millis(time),
            &PointerButtonSource::Virtual(resource),
        ) {
            self.queue_action(dispatched);
        }
    }

    fn virtual_pointer_axis(&mut self, frame: AxisFrame) {
        if !self.accept_virtual_input() {
            return;
        }
        if let Some(dispatched) = self.pointer_axis(
            frame,
            InputOrigin::VirtualPointer,
            sweets_config::ScrollFactor::DEFAULT,
            false,
        ) {
            self.queue_action(dispatched);
        }
    }

    fn accept_virtual_input(&mut self) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.notify_user_activity(InputOrigin::VirtualPointer);
        true
    }

    fn virtual_pointer_absolute_location(
        &self,
        output_name: Option<&str>,
        normalized: Point<f64, Logical>,
    ) -> Option<Point<f64, Logical>> {
        let geometry = if let Some(output_name) = output_name {
            let output = self.outputs.iter().find(|registered| {
                registered.output.name() == output_name && self.output_is_powered(output_name)
            })?;
            Rectangle::new(output.output.current_location(), output.size)
        } else {
            let (origin, size) = self.pointer_absolute_space()?;
            Rectangle::new(origin, size)
        };
        Some(map_normalized_point(geometry, normalized))
    }
}

fn map_normalized_point(
    geometry: Rectangle<i32, Logical>,
    normalized: Point<f64, Logical>,
) -> Point<f64, Logical> {
    let normalized: Point<f64, Logical> =
        Point::from((normalized.x.clamp(0.0, 1.0), normalized.y.clamp(0.0, 1.0)));
    let x = (normalized.x * f64::from(geometry.size.w))
        .min(f64::from(geometry.size.w.saturating_sub(1)));
    let y = (normalized.y * f64::from(geometry.size.h))
        .min(f64::from(geometry.size.h.saturating_sub(1)));
    Point::from((f64::from(geometry.loc.x) + x, f64::from(geometry.loc.y) + y))
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Point, Rectangle};

    use super::map_normalized_point;

    #[test]
    fn absolute_virtual_pointer_mapping_uses_the_requested_output() {
        let output = Rectangle::<i32, Logical>::new((-1280, 200).into(), (1280, 720).into());

        assert_eq!(
            map_normalized_point(output, Point::from((0.5, 0.25))),
            Point::from((-640.0, 380.0))
        );
        assert_eq!(
            map_normalized_point(output, Point::from((2.0, -1.0))),
            Point::from((-1.0, 200.0))
        );
    }
}
