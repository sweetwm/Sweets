use smithay::{
    backend::input::ButtonState,
    input::pointer::{
        AxisFrame, ButtonEvent, CursorImageStatus, CursorImageSurfaceData, MotionEvent,
    },
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER, Size},
    wayland::compositor::{SurfaceAttributes, get_parent, with_states},
};
use tracing::trace;

use crate::rendering::CursorSnapshot;

use super::State;

impl State {
    pub(crate) fn cursor_snapshot(&self) -> CursorSnapshot {
        CursorSnapshot {
            location: self.input.pointer_location,
            image: if self.is_session_locked() {
                CursorImageStatus::Hidden
            } else {
                self.input.cursor_image.clone()
            },
        }
    }

    pub(crate) fn cursor_surface(&self) -> Option<&WlSurface> {
        match &self.input.cursor_image {
            CursorImageStatus::Surface(surface) if surface.is_alive() => Some(surface),
            _ => None,
        }
    }

    pub(crate) fn pointer(&self) -> smithay::input::pointer::PointerHandle<Self> {
        self.pointer.clone()
    }

    pub(crate) fn pointer_absolute_space(
        &self,
    ) -> Option<(Point<i32, Logical>, Size<i32, Logical>)> {
        bounding_geometry(self.output_geometries().into_iter())
            .map(|geometry| (geometry.loc, geometry.size))
    }

    pub(crate) fn pointer_motion_relative(&mut self, delta: Point<f64, Logical>, time: u32) {
        let location = self.input.pointer_location + delta;
        self.move_pointer(location, time);
    }

    pub(crate) fn pointer_motion_absolute(&mut self, location: Point<f64, Logical>, time: u32) {
        self.move_pointer(location, time);
    }

    pub(crate) fn pointer_button(&mut self, button: u32, state: ButtonState, time: u32) {
        let target = self.update_pointer_focus(time);
        let serial = SERIAL_COUNTER.next_serial();
        if let Some(surface) = target.as_ref().and_then(|target| target.surface.as_ref()) {
            self.input.record_serial(serial, surface.id());
        }
        if state == ButtonState::Pressed
            && target
                .as_ref()
                .is_some_and(|target| self.try_compositor_window_grab(target, button, serial))
        {
            trace!(button, ?state, "consumed pointer button for window grab");
            return;
        }
        let pointer = self.pointer();
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state,
                serial,
                time,
            },
        );
        pointer.frame(self);
        self.finish_window_grab_pointer_repair(time);
        if !self.is_session_locked()
            && state == ButtonState::Released
            && !self.pointer().is_grabbed()
        {
            let location = self.input.pointer_location;
            let (change, output_changed) = self.shell.focus_output_at((location.x, location.y));
            self.apply_keyboard_focus(change);
            if output_changed {
                self.sync_workspace_protocol();
            }
        }
        if !self.is_session_locked() && state == ButtonState::Pressed {
            let change = target.as_ref().and_then(|target| {
                if self.layers.is_layer_root(&target.focus_surface) {
                    self.layers.focus_on_click(&target.focus_surface);
                    None
                } else {
                    self.layers.clear_on_demand_focus();
                    self.shell.focus_toplevel(&target.focus_surface)
                }
            });
            self.apply_keyboard_focus(change);
            if target.is_some() {
                self.redraw_requested = true;
            }
        }
        trace!(button, ?state, "pointer button");
    }

    pub(crate) fn pointer_axis(&mut self, frame: AxisFrame) {
        self.update_pointer_focus(frame.time);
        let pointer = self.pointer();
        pointer.axis(self, frame);
        pointer.frame(self);
        trace!(
            source = ?frame.source,
            horizontal = frame.axis.0,
            vertical = frame.axis.1,
            "pointer axis"
        );
    }

    pub(super) fn repair_pointer(&mut self) {
        self.repair_cursor_image();
        if let Some(location) = clamp_to_outputs(
            self.input.pointer_location,
            self.output_geometries().into_iter(),
        ) {
            self.input.pointer_location = location;
        }
        self.update_pointer_focus(0);
    }

    pub(super) fn set_cursor_image(&mut self, image: CursorImageStatus) {
        self.input.cursor_image = image;
        self.sync_cursor_surface_state();
        self.redraw_requested = true;
    }

    pub(super) fn handle_cursor_surface_commit(&mut self, surface: &WlSurface) -> bool {
        let root = root_surface(surface);
        let is_cursor = matches!(
            &self.input.cursor_image,
            CursorImageStatus::Surface(cursor) if cursor == &root
        );
        if !is_cursor {
            return false;
        }

        if surface == &root {
            with_states(surface, |states| {
                let Some(attributes) = states.data_map.get::<CursorImageSurfaceData>() else {
                    return;
                };
                let buffer_delta = states
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .current()
                    .buffer_delta
                    .take();
                if let Some(buffer_delta) = buffer_delta
                    && let Ok(mut attributes) = attributes.lock()
                {
                    attributes.hotspot -= buffer_delta;
                }
            });
        }
        self.redraw_requested = true;
        true
    }

    pub(super) fn forget_cursor_surface(&mut self, surface: &WlSurface) {
        if matches!(
            &self.input.cursor_image,
            CursorImageStatus::Surface(cursor) if cursor == surface
        ) {
            self.input.cursor_image = CursorImageStatus::default_named();
            self.redraw_requested = true;
        }
    }

    fn move_pointer(&mut self, location: Point<f64, Logical>, time: u32) {
        let Some(location) = clamp_to_outputs(location, self.output_geometries().into_iter())
        else {
            return;
        };
        if location == self.input.pointer_location {
            return;
        }

        let previous = self.input.pointer_location;
        self.input.pointer_location = location;
        if self.is_session_locked() {
            self.update_keyboard_focus();
        } else if !self.pointer().is_grabbed() {
            let (change, output_changed) = self.shell.focus_output_at((location.x, location.y));
            self.apply_keyboard_focus(change);
            if output_changed {
                self.sync_workspace_protocol();
            }
        }
        self.update_pointer_focus(time);
        self.finish_window_grab_pointer_repair(time);
        self.sync_cursor_surface_state();
        self.redraw_requested = true;
        trace!(
            old_x = previous.x,
            old_y = previous.y,
            x = location.x,
            y = location.y,
            "pointer moved"
        );
    }

    pub(super) fn update_pointer_focus(
        &mut self,
        time: u32,
    ) -> Option<crate::shell::PointerTarget> {
        let location = self.input.pointer_location;
        let on_output = self
            .output_geometries()
            .iter()
            .any(|geometry| geometry.to_f64().contains(location));
        let target = on_output.then(|| self.surface_under(location)).flatten();
        let focus = target.as_ref().and_then(|target| {
            target
                .surface
                .clone()
                .map(|surface| (surface, target.location))
        });
        let pointer = self.pointer();
        pointer.motion(
            self,
            focus,
            &MotionEvent {
                location: self.input.pointer_location,
                serial: SERIAL_COUNTER.next_serial(),
                time,
            },
        );
        pointer.frame(self);
        target
    }

    fn repair_cursor_image(&mut self) {
        let dead = matches!(
            &self.input.cursor_image,
            CursorImageStatus::Surface(surface) if !surface.alive()
        );
        if dead {
            self.input.cursor_image = CursorImageStatus::default_named();
            self.redraw_requested = true;
        }
    }

    fn output_geometries(&self) -> Vec<Rectangle<i32, Logical>> {
        self.outputs
            .iter()
            .filter(|output| output.size.w > 0 && output.size.h > 0)
            .map(|output| Rectangle::new(output.output.current_location(), output.size))
            .collect()
    }
}

fn root_surface(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

fn bounding_geometry(
    mut geometries: impl Iterator<Item = Rectangle<i32, Logical>>,
) -> Option<Rectangle<i32, Logical>> {
    let first = geometries.next()?;
    Some(geometries.fold(first, |bounds, geometry| bounds.merge(geometry)))
}

fn clamp_to_outputs(
    point: Point<f64, Logical>,
    geometries: impl Iterator<Item = Rectangle<i32, Logical>>,
) -> Option<Point<f64, Logical>> {
    let geometries = geometries.collect::<Vec<_>>();
    if geometries
        .iter()
        .any(|geometry| geometry.to_f64().contains(point))
    {
        return Some(point);
    }

    geometries
        .into_iter()
        .map(|geometry| {
            let minimum = geometry.loc.to_f64();
            let maximum = Point::<f64, Logical>::from((
                f64::from(geometry.loc.x + geometry.size.w - 1),
                f64::from(geometry.loc.y + geometry.size.h - 1),
            ));
            let clamped = Point::from((
                point.x.clamp(minimum.x, maximum.x),
                point.y.clamp(minimum.y, maximum.y),
            ));
            let delta = clamped - point;
            (delta.x * delta.x + delta.y * delta.y, clamped)
        })
        .min_by(|(first, _), (second, _)| first.total_cmp(second))
        .map(|(_, point)| point)
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Point, Rectangle};

    use super::clamp_to_outputs;

    #[test]
    fn pointer_clamps_to_the_nearest_active_output() {
        let outputs = [
            Rectangle::<i32, Logical>::new((0, 0).into(), (100, 100).into()),
            Rectangle::new((200, 0).into(), (100, 100).into()),
        ];

        assert_eq!(
            clamp_to_outputs(Point::from((140.0, 20.0)), outputs.into_iter()),
            Some((99.0, 20.0).into())
        );
        assert_eq!(
            clamp_to_outputs(Point::from((290.0, 50.0)), outputs.into_iter()),
            Some((290.0, 50.0).into())
        );
    }
}
