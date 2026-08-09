use smithay::{
    backend::input::ButtonState,
    input::pointer::{
        AxisFrame, ButtonEvent, CursorIcon, CursorImageStatus, CursorImageSurfaceData, MotionEvent,
        RelativeMotionEvent,
    },
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER, Size},
    wayland::compositor::{SurfaceAttributes, get_parent, with_states},
};
use tracing::trace;

use crate::{
    cursor::{CursorLoadResult, CursorTimerUpdate},
    rendering::CursorSnapshot,
    shell::PointerTarget,
};

use super::State;

use super::geometry::{bounding_geometry, clamp_to_outputs};

struct PointerFocusUpdate {
    target: Option<PointerTarget>,
    target_root_changed: bool,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::protocol::input) enum PointerRelocation {
    Input(crate::input::InputOrigin),
    Constraint,
    FocusFollow,
    WorkspaceFollow,
    NewWindowFollow,
}

impl PointerRelocation {
    fn is_automatic_follow(self) -> bool {
        matches!(
            self,
            Self::FocusFollow | Self::WorkspaceFollow | Self::NewWindowFollow
        )
    }
}

pub(crate) struct XdndPointerSnapshot {
    pub(crate) location: Point<f64, Logical>,
    pub(crate) focus: Option<(super::KeyboardFocusTarget, Point<f64, Logical>)>,
    pub(crate) buttons: Vec<u32>,
    pub(crate) time: u32,
    pub(crate) enabled: bool,
}

impl State {
    pub(crate) fn cursor_snapshot(&self) -> CursorSnapshot {
        CursorSnapshot {
            location: self.input.pointer_location,
            image: if self.is_session_locked() || self.input.cursor_hidden_after_follow() {
                CursorImageStatus::Hidden
            } else {
                self.input.cursor_image.clone()
            },
            theme: self.cursor_theme.snapshot(),
            dnd_icon: (!self.is_session_locked())
                .then(|| self.dnd_icon_snapshot())
                .flatten(),
        }
    }

    pub(crate) fn cursor_surface(&self) -> Option<&WlSurface> {
        if self.input.cursor_hidden_after_follow() {
            return None;
        }
        match &self.input.cursor_image {
            CursorImageStatus::Surface(surface) if surface.is_alive() => Some(surface),
            _ => None,
        }
    }

    pub(crate) fn pointer(&self) -> smithay::input::pointer::PointerHandle<Self> {
        self.pointer.clone()
    }

    pub(crate) fn xdnd_pointer_snapshot(&self) -> XdndPointerSnapshot {
        let focus = self.pointer.current_focus().and_then(|focus| {
            let surface_id = focus.surface_id()?;
            self.input
                .pointer_focus
                .as_ref()
                .filter(|(id, _)| *id == surface_id)
                .map(|(_, origin)| (focus, *origin))
        });
        XdndPointerSnapshot {
            location: self.input.pointer_location,
            focus,
            buttons: self.input.pressed_pointer_buttons().to_vec(),
            time: self.input.pointer_time(),
            enabled: !self.is_session_locked()
                && !self.input_method_is_suspended()
                && self.xwm_id().is_some(),
        }
    }

    pub(crate) fn pointer_absolute_space(
        &self,
    ) -> Option<(Point<i32, Logical>, Size<i32, Logical>)> {
        bounding_geometry(self.output_geometries().into_iter())
            .map(|geometry| (geometry.loc, geometry.size))
    }

    pub(crate) fn pointer_motion_relative(
        &mut self,
        delta: Point<f64, Logical>,
        delta_unaccel: Point<f64, Logical>,
        time: u32,
        utime: u64,
        origin: crate::input::InputOrigin,
    ) {
        self.input.record_pointer_time(time);
        self.reveal_cursor_after_pointer_activity(origin);
        self.refresh_pointer_constraint(time);
        let location = self.input.pointer_location + delta;
        let pointer = self.pointer();
        let focus_snapshot = self.input.pointer_focus.clone();
        let focus = pointer.current_focus().and_then(move |surface| {
            let surface_id = surface.surface_id()?;
            focus_snapshot
                .as_ref()
                .filter(|(id, _)| *id == surface_id)
                .map(|(_, origin)| (surface, *origin))
        });
        pointer.relative_motion(
            self,
            focus,
            &RelativeMotionEvent {
                delta,
                delta_unaccel,
                utime,
            },
        );
        if !self.relocate_pointer(location, time, PointerRelocation::Input(origin)) {
            pointer.frame(self);
        }
    }

    pub(crate) fn pointer_motion_absolute(
        &mut self,
        location: Point<f64, Logical>,
        time: u32,
        origin: crate::input::InputOrigin,
    ) {
        self.input.record_pointer_time(time);
        self.reveal_cursor_after_pointer_activity(origin);
        self.relocate_pointer(location, time, PointerRelocation::Input(origin));
    }

    pub(crate) fn pointer_button(
        &mut self,
        button: u32,
        state: ButtonState,
        time: u32,
        origin: crate::input::InputOrigin,
    ) {
        self.input.record_pointer_time(time);
        self.reveal_cursor_after_pointer_activity(origin);
        self.input.record_pointer_button(button, state);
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
        self.finish_dnd_pointer_repair(time);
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

    pub(crate) fn pointer_axis(&mut self, frame: AxisFrame, origin: crate::input::InputOrigin) {
        self.input.record_pointer_time(frame.time);
        self.reveal_cursor_after_pointer_activity(origin);
        self.update_pointer_focus_inner(frame.time, false);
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

    pub(in crate::protocol) fn repair_pointer(&mut self) {
        self.repair_cursor_image();
        if let Some(location) = clamp_to_outputs(
            self.input.pointer_location,
            self.output_geometries().into_iter(),
        ) {
            self.input.pointer_location = location;
        }
        self.repair_pointer_focus();
    }

    pub(in crate::protocol) fn surface_owns_pointer_target(&self, surface: &WlSurface) -> bool {
        let surface_id = surface.id();
        if self.input.pointer_target_root.as_ref() == Some(&surface_id)
            || self
                .input
                .pointer_focus
                .as_ref()
                .is_some_and(|(id, _)| id == &surface_id)
        {
            return true;
        }

        let Some(mut focused) = self
            .pointer()
            .current_focus()
            .and_then(|focus| focus.wl_surface_owned())
        else {
            return false;
        };
        loop {
            if focused == *surface {
                return true;
            }
            let Some(parent) = get_parent(&focused) else {
                return false;
            };
            focused = parent;
        }
    }

    pub(in crate::protocol) fn set_cursor_image(&mut self, image: CursorImageStatus) {
        if self.input.cursor_image != image {
            self.cursor_theme.cursor_changed();
        }
        self.input.cursor_image = image;
        self.sync_cursor_surface_state();
        self.redraw_requested = true;
    }

    pub(in crate::protocol) fn handle_cursor_surface_commit(
        &mut self,
        surface: &WlSurface,
    ) -> bool {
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

    pub(in crate::protocol) fn forget_cursor_surface(&mut self, surface: &WlSurface) {
        if matches!(
            &self.input.cursor_image,
            CursorImageStatus::Surface(cursor) if cursor == surface
        ) {
            self.input.cursor_image = CursorImageStatus::default_named();
            self.cursor_theme.cursor_changed();
            self.redraw_requested = true;
        }
    }

    pub(in crate::protocol) fn move_pointer(
        &mut self,
        location: Point<f64, Logical>,
        time: u32,
    ) -> bool {
        self.relocate_pointer(location, time, PointerRelocation::Constraint)
    }

    pub(in crate::protocol) fn follow_focused_toplevel(&mut self) {
        let config = self.input.pointer_config();
        if !config.follow_focus() || self.pointer().is_grabbed() {
            return;
        }
        let Some(location) = self
            .shell
            .focused_toplevel_pointer_location(config.follow_focus_behavior())
        else {
            return;
        };
        self.relocate_pointer(
            location,
            self.input.pointer_time(),
            PointerRelocation::FocusFollow,
        );
    }

    pub(in crate::protocol) fn follow_workspace(&mut self) {
        let config = self.input.pointer_config();
        if !config.follow_workspace() || self.is_session_locked() || self.pointer().is_grabbed() {
            return;
        }
        let Some(location) = self
            .shell
            .workspace_pointer_location(config.follow_focus_behavior())
        else {
            return;
        };
        self.relocate_pointer(
            location,
            self.input.pointer_time(),
            PointerRelocation::WorkspaceFollow,
        );
    }

    pub(in crate::protocol::input) fn relocate_pointer(
        &mut self,
        location: Point<f64, Logical>,
        time: u32,
        relocation: PointerRelocation,
    ) -> bool {
        let Some(location) = clamp_to_outputs(location, self.output_geometries().into_iter())
        else {
            return false;
        };
        if location == self.input.pointer_location {
            if relocation.is_automatic_follow() {
                self.update_pointer_focus_inner(time, false);
                self.apply_follow_cursor_visibility();
            }
            return false;
        }
        if !relocation.is_automatic_follow() && self.pointer_constraint_blocks(location, time) {
            return false;
        }

        let remember_position = matches!(
            relocation,
            PointerRelocation::Input(crate::input::InputOrigin::Physical)
        ) && !self.is_session_locked()
            && !self.pointer().is_grabbed();
        let previous = self.input.pointer_location;
        self.input.pointer_location = location;
        if self.is_session_locked() {
            self.update_keyboard_focus();
        } else if !relocation.is_automatic_follow() && !self.pointer().is_grabbed() {
            let (change, output_changed) = self.shell.focus_output_at((location.x, location.y));
            self.apply_keyboard_focus(change);
            if output_changed {
                self.sync_workspace_protocol();
            }
        }
        let focus = self.update_pointer_focus_inner(time, true);
        if focus.target_root_changed && !relocation.is_automatic_follow() {
            self.focus_toplevel_on_pointer_entry(focus.target.as_ref());
        }
        if remember_position && let Some(target) = focus.target.as_ref() {
            self.shell
                .remember_toplevel_pointer_position(&target.focus_surface, location);
        }
        self.finish_window_grab_pointer_repair(time);
        self.sync_cursor_surface_state();
        self.sync_dnd_icon_state();
        if relocation.is_automatic_follow() {
            self.apply_follow_cursor_visibility();
        }
        self.redraw_requested = true;
        trace!(
            old_x = previous.x,
            old_y = previous.y,
            x = location.x,
            y = location.y,
            ?relocation,
            "pointer moved"
        );
        true
    }

    pub(in crate::protocol) fn update_pointer_focus(&mut self, time: u32) -> Option<PointerTarget> {
        self.update_pointer_focus_inner(time, true).target
    }

    fn repair_pointer_focus(&mut self) {
        self.update_pointer_focus_inner(0, false);
    }

    fn update_pointer_focus_inner(
        &mut self,
        time: u32,
        always_send_motion: bool,
    ) -> PointerFocusUpdate {
        let location = self.input.pointer_location;
        let on_output = self
            .output_geometries()
            .iter()
            .any(|geometry| geometry.to_f64().contains(location));
        let target = on_output.then(|| self.surface_under(location)).flatten();
        let target_root = target.as_ref().map(|target| target.focus_surface.id());
        let target_root_changed = self.input.pointer_target_root != target_root;
        self.input.pointer_target_root = target_root;
        let focus = target.as_ref().and_then(|target| {
            target.surface.clone().map(|surface| {
                let focus = self
                    .shell
                    .x11_surface_for_root(&target.focus_surface)
                    .map(super::KeyboardFocusTarget::x11)
                    .unwrap_or_else(|| super::KeyboardFocusTarget::wayland(surface));
                (focus, target.location)
            })
        });
        let focus_snapshot = focus
            .as_ref()
            .and_then(|(surface, origin)| surface.surface_id().map(|id| (id, *origin)));
        let focus_changed = self.input.pointer_focus != focus_snapshot;
        self.input.pointer_focus = focus_snapshot;
        if !always_send_motion && !focus_changed {
            self.refresh_pointer_constraint(time);
            return PointerFocusUpdate {
                target,
                target_root_changed,
            };
        }
        let pointer = self.pointer();
        let previous_protocol_focus = pointer.current_focus();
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
        if pointer.current_focus() != previous_protocol_focus {
            self.pointer_focus_will_change();
        }
        self.refresh_pointer_constraint(time);
        PointerFocusUpdate {
            target,
            target_root_changed,
        }
    }

    fn focus_toplevel_on_pointer_entry(&mut self, target: Option<&PointerTarget>) {
        if self.is_session_locked() || self.pointer().is_grabbed() {
            return;
        }
        if self
            .keyboard
            .current_focus()
            .as_ref()
            .and_then(|focus| focus.wl_surface_owned())
            .is_some_and(|surface| self.layers.is_layer_root(&surface))
        {
            return;
        }
        let Some(target) =
            target.filter(|target| !self.layers.is_layer_root(&target.focus_surface))
        else {
            return;
        };
        if self
            .shell
            .retain_dialog_focus_on_pointer_entry(&target.focus_surface)
        {
            return;
        }
        let change = self
            .shell
            .focus_toplevel_automatically(&target.focus_surface);
        self.apply_keyboard_focus(change);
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

    pub(in crate::protocol) fn output_geometries(&self) -> Vec<Rectangle<i32, Logical>> {
        self.outputs
            .iter()
            .filter(|output| output.size.w > 0 && output.size.h > 0)
            .map(|output| Rectangle::new(output.output.current_location(), output.size))
            .collect()
    }

    pub(crate) fn refresh_cursor_theme(&mut self) {
        self.cursor_theme.request(CursorIcon::Default, 1);
        if self.xwm.is_some() {
            self.cursor_theme.request_x11_default(self.x11_client_scale);
        }
        let active = self.active_named_cursor();
        if let Some((icon, scale)) = active {
            self.cursor_theme.request(icon, scale);
        }
        self.cursor_theme
            .update_animation(active.map(|active| active.0), active.map(|active| active.1));
    }

    pub(crate) fn apply_cursor_load_result(&mut self, result: CursorLoadResult) {
        if self.cursor_theme.apply_result(result) {
            self.sync_x11_root_cursor();
            self.redraw_requested = true;
        }
    }

    pub(crate) fn replace_cursor_config(&mut self, config: &sweets_config::CursorConfig) {
        self.cursor_theme.replace_config(config);
        self.cursor_theme.request(CursorIcon::Default, 1);
        if self.xwm.is_some() {
            self.cursor_theme.request_x11_default(self.x11_client_scale);
        }
        self.sync_x11_settings();
        self.redraw_requested = true;
    }

    pub(crate) fn take_cursor_timer_update(&mut self) -> CursorTimerUpdate {
        self.cursor_theme.take_timer_update()
    }

    pub(crate) fn handle_cursor_timer(&mut self, revision: u64) {
        if self.cursor_theme.handle_timer(revision) {
            self.redraw_requested = true;
        }
    }

    fn active_named_cursor(&self) -> Option<(smithay::input::pointer::CursorIcon, i32)> {
        if self.is_session_locked() || self.input.cursor_hidden_after_follow() {
            return None;
        }
        let CursorImageStatus::Named(icon) = self.input.cursor_image else {
            return None;
        };
        self.outputs
            .iter()
            .find(|output| {
                self.output_is_powered(&output.output.name())
                    && Rectangle::new(output.output.current_location(), output.size)
                        .to_f64()
                        .contains(self.input.pointer_location)
            })
            .map(|output| (icon, output.output.current_scale().integer_scale()))
    }
}

fn root_surface(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}
