use smithay::{
    backend::input::{ButtonState, InputTime},
    input::pointer::{
        AxisFrame, ButtonEvent, CursorIcon, CursorImageStatus, CursorImageSurfaceData, MotionEvent,
        RelativeMotionEvent,
    },
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER, Size},
    wayland::compositor::{SurfaceAttributes, get_parent, with_states},
};
use tracing::{debug, info, trace};

use crate::{
    cursor::{CursorLoadResult, CursorTimerUpdate},
    input::{ButtonMatch, DispatchedAction, GrabRequest, InputOrigin, PointerButtonSource},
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
    ClientWarp,
    FocusFollow,
    WorkspaceFollow,
    NewWindowFollow,
}

impl PointerRelocation {
    fn preserves_explicit_focus(self) -> bool {
        matches!(self, Self::ClientWarp) || self.is_automatic_follow()
    }

    fn is_automatic_follow(self) -> bool {
        matches!(
            self,
            Self::FocusFollow | Self::WorkspaceFollow | Self::NewWindowFollow
        )
    }
}

impl State {
    /// compositor owned logical position and the registered output containing it
    pub(crate) fn ipc_pointer_state(&self) -> (Point<f64, Logical>, Option<String>) {
        let location = self.input.pointer_location;
        let output = output_containing_pointer(
            location,
            self.outputs
                .iter()
                .filter(|registered| {
                    registered.size.w > 0
                        && registered.size.h > 0
                        && self.output_is_powered(&registered.output.name())
                })
                .map(|registered| {
                    (
                        registered.output.name(),
                        Rectangle::new(registered.output.current_location(), registered.size),
                    )
                }),
        );
        (location, output)
    }

    pub(crate) fn cursor_snapshot(&self) -> CursorSnapshot {
        CursorSnapshot {
            location: self.input.pointer_location,
            image: self.displayed_cursor_image().clone(),
            theme: self.cursor_theme.snapshot(),
            dnd_icon: (!self.is_session_locked())
                .then(|| self.dnd_icon_snapshot())
                .flatten(),
        }
    }

    pub(crate) fn cursor_surface(&self) -> Option<&WlSurface> {
        match self.displayed_cursor_image() {
            CursorImageStatus::Surface(surface) if surface.is_alive() => Some(surface),
            _ => None,
        }
    }

    fn displayed_cursor_image(&self) -> &CursorImageStatus {
        if self.is_session_locked() {
            return if self.session_lock_owns_pointer_target() {
                &self.input.cursor_image
            } else {
                &CursorImageStatus::Named(CursorIcon::Default)
            };
        }
        if self.ipc_pick_active() {
            return &CursorImageStatus::Named(CursorIcon::Crosshair);
        }
        if self.input.cursor_hidden() {
            return &CursorImageStatus::Hidden;
        }
        &self.input.cursor_image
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

    pub(crate) fn pointer_motion_relative(
        &mut self,
        delta: Point<f64, Logical>,
        delta_unaccel: Point<f64, Logical>,
        time: InputTime,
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
                time,
            },
        );
        if !self.relocate_pointer(location, time, PointerRelocation::Input(origin)) {
            pointer.frame(self);
        }
    }

    pub(crate) fn pointer_motion_absolute(
        &mut self,
        location: Point<f64, Logical>,
        time: InputTime,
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
        time: InputTime,
        source: &PointerButtonSource,
    ) -> Option<DispatchedAction> {
        let origin = match source {
            PointerButtonSource::Physical(_) => InputOrigin::Physical,
            PointerButtonSource::Virtual(_) => InputOrigin::VirtualPointer,
        };
        self.input.record_pointer_time(time);
        self.reveal_cursor_after_pointer_activity(origin);
        let first_press =
            state == ButtonState::Pressed && !self.input.pointer_buttons_are_pressed();
        if !self.input.record_pointer_button(button, state, source) {
            return None;
        }
        if state == ButtonState::Pressed && self.shell.overview_is_driven() {
            self.cancel_compositor_swipe();
        }
        if state == ButtonState::Pressed {
            self.input.pending_pointer_focus = None;
            self.note_bindings_overlay_input();
        }
        if state == ButtonState::Released && self.input.button_is_suppressed(button) {
            // Smithay must retire the press even when its recipient cannot see the release
            self.dispatch_pointer_button(&ButtonEvent {
                button,
                state,
                serial: SERIAL_COUNTER.next_serial(),
                time,
            });
            self.input.release_suppressed_button(button);
            self.finish_pointer_click_reveal(button);
            trace!(button, "consumed the release of a pointer button");
            return None;
        }
        if !self.is_session_locked() && (self.ipc_pick_active() || self.window_grab_active()) {
            self.dispatch_pointer_button(&ButtonEvent {
                button,
                state,
                serial: SERIAL_COUNTER.next_serial(),
                time,
            });
            return None;
        }
        let settled_transform =
            state == ButtonState::Pressed && self.shell.settle_transformed_presentations();
        if settled_transform {
            // until inverse-transform hit testing is proven, an opening transform
            // yields to the first genuine button before focus or grab routing.
            self.request_redraw();
        }
        let target = self.update_pointer_focus(time);
        let tab = target.as_ref().and_then(|target| target.tab);
        let matched = (state == ButtonState::Pressed)
            .then(|| self.match_pointer_button(button, tab.is_some()))
            .flatten();
        let serial = SERIAL_COUNTER.next_serial();
        if let Some(ButtonMatch::Grab(GrabRequest::PanStrip)) = matched {
            self.input.suppress_button(button);
            self.try_strip_pan_grab(button, serial, time);
            return None;
        }
        if !self.pointer.is_grabbed()
            && let Some(hit) = tab
        {
            if state == ButtonState::Pressed {
                if let Some(tab) = hit.member() {
                    if button == super::grab::BTN_LEFT {
                        self.layers.clear_on_demand_focus();
                        let change = self.shell.focus_tab(tab);
                        self.apply_keyboard_focus(change);
                        if !target
                            .as_ref()
                            .is_some_and(|target| self.start_tab_grab(target, serial))
                        {
                            self.input.suppress_button(button);
                        }
                    } else {
                        self.input.suppress_button(button);
                        if button == 0x112 {
                            self.shell.close_tab_on_middle_click(tab);
                        }
                    }
                } else {
                    self.input.suppress_button(button);
                }
                self.request_redraw();
            }
            return None;
        }
        if let Some(surface) = target.as_ref().and_then(|target| target.surface.as_ref()) {
            self.input.record_serial(serial, surface.id());
        }
        if let Some(matched) = matched {
            match matched {
                ButtonMatch::Grab(request) => {
                    if let Some(target) = target.as_ref()
                        && self.try_compositor_window_grab(target, request, button, serial)
                    {
                        trace!(button, "consumed pointer button for window grab");
                        return None;
                    }
                }
                ButtonMatch::CoolingDown => {
                    debug!(button, "declined a mouse binding inside its cooldown");
                    return None;
                }
                ButtonMatch::Action(dispatched) => {
                    // a bound button acts on the window it was pressed over,
                    // exactly as the interactive grab already does
                    self.focus_toplevel_under_pointer(target.as_ref());
                    info!(button, action = dispatched.log_name(), "shortcut matched");
                    return Some(dispatched);
                }
            }
        }
        if !self.pointer.is_grabbed()
            && self.overview_owns_input()
            && (target.is_none() || self.overview_press.is_some())
        {
            if button == super::grab::BTN_LEFT {
                match state {
                    ButtonState::Pressed => self.begin_overview_click(),
                    ButtonState::Released => self.finish_overview_click(),
                }
            } else if state == ButtonState::Pressed {
                self.input.suppress_button(button);
                if button == 0x112 {
                    self.close_overview_window_under_pointer();
                }
            }
            return None;
        }
        if state == ButtonState::Pressed
            && button == super::grab::BTN_LEFT
            && let Some(target) = target.as_ref()
            && let Some(edge) = target.resize_edge
            && self.try_border_resize_grab(target, edge, button, serial)
        {
            trace!(button, "consumed pointer button for a border resize");
            return None;
        }
        self.dispatch_ordinary_pointer_button(
            target.as_ref(),
            first_press,
            &ButtonEvent {
                button,
                state,
                serial,
                time,
            },
        );
        trace!(button, ?state, "pointer button");
        None
    }

    fn dispatch_ordinary_pointer_button(
        &mut self,
        target: Option<&PointerTarget>,
        first_press: bool,
        event: &ButtonEvent,
    ) {
        let focus_target = self.focus_click_target(target, first_press);
        let focus_before_delivery = focus_target.is_some();
        let previous_focus = focus_before_delivery
            .then(|| self.keyboard.current_focus())
            .flatten();
        if event.state == ButtonState::Pressed {
            // A window grab disarms click-to-reveal before reaching this path.
            let managed =
                target.is_some_and(|target| !self.layers.is_layer_root(&target.focus_surface));
            self.input.arm_click_reveal(managed.then_some(event.button));
            if !self.is_session_locked() && !self.pointer().is_grabbed() {
                let location = self.input.pointer_location;
                let (change, output_changed) = self.shell.focus_output_at((location.x, location.y));
                self.apply_keyboard_focus(change);
                if output_changed {
                    self.sync_workspace_protocol();
                }
            }
        }
        if focus_before_delivery {
            self.focus_toplevel_under_pointer(target);
            let focused = self.keyboard.current_focus();
            let focused_view = focused
                .as_ref()
                .and_then(|focus| focus.wl_surface_owned())
                .and_then(|surface| self.shell.keyboard_focus_view(&surface));
            if focused_view == focus_target && focused != previous_focus {
                self.input.suppress_button(event.button);
                debug!(
                    button = event.button,
                    "consumed a click that changed keyboard focus"
                );
                return;
            }
        }
        self.dispatch_pointer_button(event);
        if event.state == ButtonState::Released {
            self.finish_pointer_click_reveal(event.button);
        } else if !focus_before_delivery {
            self.focus_toplevel_under_pointer(target);
        }
    }

    fn focus_click_target(
        &self,
        target: Option<&PointerTarget>,
        first_press: bool,
    ) -> Option<crate::desktop::ViewId> {
        if !first_press
            || !self.input.pointer_config().swallow_focus_click()
            || self.is_session_locked()
            || self.pointer.is_grabbed()
        {
            return None;
        }
        let target = target.filter(|target| target.surface.is_some())?;
        let id = self.shell.keyboard_focus_view(&target.focus_surface)?;
        Some(self.shell.explicit_modal_focus_target(id))
    }

    fn finish_pointer_click_reveal(&mut self, button: u32) {
        if !self.is_session_locked()
            && !self.pointer.is_grabbed()
            && self.input.take_click_reveal(button)
        {
            self.reveal_clicked_window();
        }
    }

    fn dispatch_pointer_button(&mut self, event: &ButtonEvent) {
        let pointer = self.pointer();
        pointer.button(self, event);
        pointer.frame(self);
        self.refresh_hot_corner_dwell();
        self.finish_window_grab_pointer_repair(event.time);
        self.finish_dnd_pointer_repair(event.time);
    }

    pub(crate) fn retire_pointer_buttons(&mut self, source: &PointerButtonSource) {
        let buttons = self.input.pointer_buttons_from(source);
        if buttons.is_empty() {
            return;
        }
        if let Some(start) = self.pointer.grab_start_data()
            && self.input.pointer_button_owner(start.button) == Some(source)
        {
            self.cancel_window_grab();
            if self.strip_dnd_grab().is_some() {
                self.input.suppress_button(start.button);
                self.cancel_dnd_grab();
            }
        }
        let time = InputTime::now();
        for button in buttons {
            if self
                .input
                .record_pointer_button(button, ButtonState::Released, source)
            {
                self.input.cancel_click_reveal_for(button);
                if self.is_session_locked() && matches!(source, PointerButtonSource::Virtual(_)) {
                    self.input.suppress_button(button);
                }
                self.dispatch_pointer_button(&ButtonEvent {
                    button,
                    state: ButtonState::Released,
                    serial: SERIAL_COUNTER.next_serial(),
                    time,
                });
                self.input.release_suppressed_button(button);
            }
        }
        self.repair_pointer();
    }

    /// a held button keeps its implicit grab, which would send pointer input to the window
    /// behind the lock screen
    pub(in crate::protocol) fn release_pointer_for_lock(&mut self) {
        for source in self.input.virtual_pointer_button_sources() {
            self.retire_pointer_buttons(&source);
        }
        self.input.suppress_pressed_buttons();
        if self.pointer.is_grabbed() {
            let pointer = self.pointer.clone();
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), InputTime::now());
        }
    }

    /// resolves mouse button against the configured bindings
    fn match_pointer_button(&mut self, button: u32, over_tab: bool) -> Option<ButtonMatch> {
        if self.pointer.is_grabbed() {
            return None;
        }
        let locked = self.is_session_locked();
        let modifiers = self.keyboard.modifier_state();
        self.input
            .match_pointer_button(button, &modifiers, locked, over_tab)
    }

    /// gives keyboard focus to whatever a press landed on
    fn focus_toplevel_under_pointer(&mut self, target: Option<&PointerTarget>) {
        if self.is_session_locked() {
            return;
        }
        let Some(target) = target else {
            return;
        };
        let change = if self.layers.is_layer_root(&target.focus_surface) {
            self.layers.focus_on_click(&target.focus_surface);
            None
        } else {
            self.layers.clear_on_demand_focus();
            if let Some(id) = self.shell.keyboard_focus_view(&target.focus_surface) {
                let modal = self.shell.explicit_modal_focus_target(id);
                if modal != id {
                    self.focus_view(modal, crate::shell::CoverPolicy::Keep);
                    return;
                }
            }
            self.shell.focus_toplevel(&target.focus_surface)
        };
        self.apply_keyboard_focus(change);
        self.redraw_requested = true;
    }

    /// scrolls the clicked windows column into view, after the release
    fn reveal_clicked_window(&mut self) {
        if !self.shell.reveal_focused_window() {
            return;
        }
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn pointer_axis(
        &mut self,
        frame: AxisFrame,
        origin: crate::input::InputOrigin,
        scroll_factor: sweets_config::ScrollFactor,
        native_scroll: bool,
    ) -> Option<DispatchedAction> {
        self.input.cancel_tap_candidate();
        self.input.cancel_binding_hold();
        self.input.record_scroll_frame(&frame);
        self.reveal_cursor_after_pointer_activity(origin);
        self.note_bindings_overlay_input();
        let target = self.update_pointer_focus_inner(frame.time, false).target;
        if !self.pointer.is_grabbed()
            && let Some(hit) = target.as_ref().and_then(|target| target.tab)
        {
            if !self.shell.tab_scroll_to_switch() {
                self.input.forget_tab_scroll();
                debug!("tab wheel switching is disabled");
                return None;
            }
            if let Some(tab) = hit.member()
                && let Some(direction) = self.input.tab_scroll_direction(&frame)
                && let Some(next) = self.shell.wheel_tab(tab, direction)
            {
                self.layers.clear_on_demand_focus();
                let change = self.shell.focus_tab(next);
                self.apply_keyboard_focus(change);
                self.request_redraw();
            }
            return None;
        }
        // bindings read the unscaled frame, so a detent stays one detent
        // whatever factor the device has
        if let Some(dispatched) = self.match_pointer_scroll(&frame) {
            self.shell.forget_overview_scroll();
            return dispatched;
        }
        let modifiers = self.keyboard.modifier_state();
        if !self.is_session_locked()
            && !self.pointer.is_grabbed()
            && target.is_none()
            && !(modifiers.ctrl
                || modifiers.alt
                || modifiers.shift
                || modifiers.logo
                || modifiers.iso_level3_shift
                || modifiers.iso_level5_shift)
            && self
                .shell
                .overview_axis(self.input.pointer_location, &frame)
        {
            self.request_redraw();
            return None;
        }
        self.shell.forget_overview_scroll();
        let frame = self.input.scale_scroll(frame, scroll_factor, native_scroll);
        let pointer = self.pointer();
        pointer.axis(self, frame);
        pointer.frame(self);
        trace!(
            source = ?frame.source,
            horizontal = frame.axis.0,
            vertical = frame.axis.1,
            "pointer axis"
        );
        None
    }

    /// scroll frame against the configured bindings
    fn match_pointer_scroll(&mut self, frame: &AxisFrame) -> Option<Option<DispatchedAction>> {
        if self.pointer.is_grabbed() {
            self.input.forget_scroll_ticks();
            return None;
        }
        let locked = self.is_session_locked();
        let modifiers = self.keyboard.modifier_state();
        if !self.input.scroll_is_bound(&modifiers, locked) {
            self.input.forget_scroll_ticks();
            return None;
        }
        let dispatched = self.input.match_scroll(frame, &modifiers, locked);
        if let Some(dispatched) = &dispatched {
            info!(action = dispatched.log_name(), "shortcut matched");
        }
        Some(dispatched)
    }

    pub(crate) fn opening_pointer(&self) -> Option<(f64, f64)> {
        self.input
            .pointer_observed
            .then_some((self.input.pointer_location.x, self.input.pointer_location.y))
    }

    /// starts the pointer in the middle of the output the desktop selected,
    /// which is the one focus_at_startup names when a rule sets it
    pub(crate) fn place_pointer_at_startup(&mut self) {
        let Some(location) = self.shell.selected_output_center() else {
            return;
        };
        self.input.pointer_location = location;
        debug!(
            x = location.x,
            y = location.y,
            "placed the pointer on the selected output"
        );
    }

    pub(in crate::protocol) fn repair_pointer(&mut self) {
        // client teardown can leave pointer resources alive until dispatch finishes
        if self
            .disconnect_pending
            .load(std::sync::atomic::Ordering::Acquire)
        {
            debug!("deferred pointer repair until disconnected clients are pruned");
            return;
        }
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

    /// re-reads the border-resize hover from wherever the pointer now is
    pub(in crate::protocol) fn sync_border_resize_cursor(&mut self) {
        let location = self.input.pointer_location;
        let edge = self
            .surface_under(location)
            .and_then(|target| target.resize_edge);
        self.sync_border_resize_cursor_for(edge);
    }

    /// owns the cursor shape over a window's border and hands it back on leave
    fn sync_border_resize_cursor_for(&mut self, edge: Option<crate::desktop::ResizeEdge>) {
        if self.pointer.is_grabbed() {
            return;
        }
        if !self.input.set_border_resize_cursor(edge) {
            return;
        }
        let image = edge.map_or_else(CursorImageStatus::default_named, |edge| {
            CursorImageStatus::Named(super::grab::cursor_for_resize(edge))
        });
        self.set_cursor_image(image);
    }

    pub(in crate::protocol) fn forget_border_resize_cursor(&mut self) {
        self.input.forget_border_resize_cursor();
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
        time: InputTime,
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
        time: InputTime,
        relocation: PointerRelocation,
    ) -> bool {
        if self.ipc_pick_active() && !matches!(relocation, PointerRelocation::Input(_)) {
            return false;
        }
        if self.overview_owns_input() && relocation.is_automatic_follow() {
            return false;
        }
        if !matches!(relocation, PointerRelocation::Input(_)) {
            self.input.pending_pointer_focus = None;
        }
        let Some(location) = clamp_to_outputs(location, self.output_geometries().into_iter())
        else {
            return false;
        };
        if location == self.input.pointer_location {
            if matches!(relocation, PointerRelocation::Input(_)) {
                self.input.pointer_observed = true;
            }
            if relocation.preserves_explicit_focus() {
                self.update_pointer_focus_inner(time, false);
                if relocation.is_automatic_follow() {
                    self.apply_follow_cursor_visibility();
                }
            }
            return false;
        }
        if !relocation.is_automatic_follow() && self.pointer_constraint_blocks(location, time) {
            return false;
        }
        if matches!(relocation, PointerRelocation::Input(_)) {
            self.input.pointer_observed = true;
        }

        let remember_position = matches!(
            relocation,
            PointerRelocation::Input(crate::input::InputOrigin::Physical)
        ) && !self.is_session_locked()
            && !self.pointer().is_grabbed();
        let previous = self.input.pointer_location;
        self.input.pointer_location = location;
        let mut selected_output_changed = false;
        if matches!(relocation, PointerRelocation::Input(_)) {
            self.advance_overview_press();
        }
        if self.is_session_locked() {
            self.update_keyboard_focus();
        } else if !relocation.preserves_explicit_focus() && !self.pointer().is_grabbed() {
            let (change, output_changed) = self.shell.focus_output_at((location.x, location.y));
            self.apply_keyboard_focus(change);
            if output_changed {
                self.input.pending_pointer_focus = None;
                self.sync_workspace_protocol();
            }
            selected_output_changed = output_changed;
        }
        let focus = self.update_pointer_focus_inner(time, true);
        if !self.window_grab_ended
            && (matches!(relocation, PointerRelocation::Input(_))
                || (self.input.pointer_config().focus_follows_mouse_threshold() == 0
                    && focus.target_root_changed
                    && !relocation.preserves_explicit_focus()))
        {
            self.focus_toplevel_on_pointer_motion(focus.target.as_ref(), focus.target_root_changed);
        }
        if remember_position && let Some(target) = focus.target.as_ref() {
            self.shell
                .remember_toplevel_pointer_position(&target.focus_surface, location);
        }
        self.finish_window_grab_pointer_repair(time);
        self.observe_drag_scroll();
        self.sync_cursor_surface_state();
        self.sync_dnd_icon_state();
        if relocation.is_automatic_follow() {
            self.apply_follow_cursor_visibility();
        }
        self.handle_hot_corner_motion(matches!(
            relocation,
            PointerRelocation::Input(crate::input::InputOrigin::Physical)
        ));
        self.refresh_dnd_overview();
        if selected_output_changed
            || self.dnd.active
            || self.window_grab_active()
            || self.overview_owns_input()
        {
            // these draw more than the cursor from the pointer's position
            self.redraw_requested = true;
        } else {
            for output in &mut self.outputs {
                let bounds = Rectangle::new(output.output.current_location(), output.size);
                output.cursor_moved |= cursor_crosses(bounds, previous, location);
            }
        }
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

    pub(in crate::protocol) fn update_pointer_focus(
        &mut self,
        time: InputTime,
    ) -> Option<PointerTarget> {
        self.update_pointer_focus_inner(time, true).target
    }

    fn repair_pointer_focus(&mut self) {
        self.update_pointer_focus_inner(self.input.pointer_time(), false);
    }

    pub(in crate::protocol) fn close_focus_pointer(
        &self,
        closing: &WlSurface,
    ) -> Option<Point<f64, Logical>> {
        if !self.input.pointer_config().focus_under_pointer_on_close()
            || !self.shell.is_focused_toplevel(closing)
        {
            return None;
        }
        if self.is_session_locked()
            || self.overview_owns_input()
            || self.ipc_pick_active()
            || self.pointer().is_grabbed()
            || self.keyboard.is_grabbed()
            || self
                .keyboard
                .current_focus()
                .is_some_and(|focus| focus.wl_surface_owned().as_ref() != Some(closing))
        {
            debug!("declined pointer focus on close during another seat interaction");
            return None;
        }
        let point = self.input.pointer_location;
        let on_selected_output = self.outputs.iter().any(|output| {
            self.shell.selected_output_name() == Some(output.output.name().as_str())
                && Rectangle::new(output.output.current_location(), output.size)
                    .to_f64()
                    .contains(point)
        });
        if !on_selected_output {
            debug!("declined pointer focus on close outside the selected output");
            return None;
        }
        if self.overlay_pointer_target(point).is_some()
            || (!self.shell.special_workspace_presented_at(point)
                && self.layer_above_windows_under(point).is_some())
        {
            debug!("declined pointer focus on close over a layer");
            return None;
        }
        Some(point)
    }

    fn update_pointer_focus_inner(
        &mut self,
        time: InputTime,
        always_send_motion: bool,
    ) -> PointerFocusUpdate {
        let location = self.input.pointer_location;
        let on_output = self
            .output_geometries()
            .iter()
            .any(|geometry| geometry.to_f64().contains(location));
        let target = (on_output && (!self.ipc_pick_active() || self.is_session_locked()))
            .then(|| self.surface_under(location))
            .flatten();
        let context = if self.input.uses_desktop_pointer_context() {
            self.pointer_binding_context(target.as_ref(), on_output)
        } else {
            sweets_config::BindingContext::All
        };
        self.input.set_pointer_context(context);
        let hover = (target.is_none() && self.overview_owns_input() && !self.is_session_locked())
            .then_some(location);
        self.shell.update_overview_pointer(hover);
        if target.is_none()
            && self.overview_owns_input()
            && !self.pointer.is_grabbed()
            && self.input.cursor_image != CursorImageStatus::default_named()
        {
            self.set_cursor_image(CursorImageStatus::default_named());
        }
        let tab = target.as_ref().is_some_and(|target| target.tab.is_some());
        let member = target
            .as_ref()
            .and_then(|target| target.tab)
            .and_then(|hit| hit.member());
        let tab_changed = self.input.set_tab_cursor(tab, member);
        self.sync_border_resize_cursor_for(target.as_ref().and_then(|target| target.resize_edge));
        if tab && tab_changed && !self.pointer.is_grabbed() {
            self.set_cursor_image(CursorImageStatus::default_named());
        }
        let target_root = target.as_ref().map(|target| target.focus_surface.id());
        let target_root_changed = self.input.pointer_target_root != target_root;
        if self
            .input
            .pending_pointer_focus
            .as_ref()
            .is_some_and(|(pending, _)| Some(pending) != target_root.as_ref())
        {
            self.input.pending_pointer_focus = None;
        }
        self.input.pointer_target_root = target_root;
        let focus = target.as_ref().and_then(|target| {
            target.surface.clone().map(|surface| {
                let focus = match self.shell.x11_surface_for_root(&target.focus_surface) {
                    Some(window) => super::KeyboardFocusTarget::x11_pointer(window, surface),
                    None => super::KeyboardFocusTarget::wayland(surface),
                };
                (focus, target.location)
            })
        });
        let focus_snapshot = focus
            .as_ref()
            .and_then(|(surface, origin)| surface.surface_id().map(|id| (id, *origin)));
        let focus_changed = self.input.pointer_focus != focus_snapshot;
        self.input.pointer_focus = focus_snapshot;
        let protocol_focus_id = self
            .pointer()
            .current_focus()
            .and_then(|focus| focus.surface_id());
        if !always_send_motion
            && !focus_changed
            && self.input.scroll_focus_matches(&protocol_focus_id)
        {
            self.refresh_pointer_constraint(time);
            return PointerFocusUpdate {
                target,
                target_root_changed,
            };
        }
        let pointer = self.pointer();
        let previous_protocol_focus = pointer.current_focus();
        self.begin_pointer_focus_dispatch(time);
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
        let current_protocol_focus = pointer.current_focus();
        let focus_id = current_protocol_focus
            .as_ref()
            .and_then(|focus| focus.surface_id());
        if !self.input.scroll_focus_matches(&focus_id) {
            let surface = current_protocol_focus
                .as_ref()
                .and_then(|focus| focus.wl_surface_owned());
            let factors = surface
                .as_ref()
                .map(|surface| self.shell.scroll_factors_for_surface(surface))
                .unwrap_or_default();
            self.input.set_scroll_focus(focus_id, factors);
        }
        if current_protocol_focus != previous_protocol_focus {
            self.pointer_focus_will_change();
        }
        self.finish_pointer_focus_dispatch();
        self.refresh_pointer_constraint(time);
        PointerFocusUpdate {
            target,
            target_root_changed,
        }
    }

    fn focus_toplevel_on_pointer_motion(
        &mut self,
        target: Option<&PointerTarget>,
        target_root_changed: bool,
    ) {
        // outermost, so a disabled policy cannot reorder the guards below it
        if self.overview_owns_input() || !self.input.pointer_config().focus_follows_mouse() {
            self.input.pending_pointer_focus = None;
            return;
        }
        if self.is_session_locked() || self.pointer().is_grabbed() {
            self.input.pending_pointer_focus = None;
            return;
        }
        if self
            .keyboard
            .current_focus()
            .as_ref()
            .and_then(|focus| focus.wl_surface_owned())
            .is_some_and(|surface| self.layers.is_layer_root(&surface))
        {
            self.input.pending_pointer_focus = None;
            return;
        }
        let Some(target) = target.filter(|target| {
            target.tab.is_none() && !self.layers.is_layer_root(&target.focus_surface)
        }) else {
            self.input.pending_pointer_focus = None;
            return;
        };
        if self
            .shell
            .retain_dialog_focus_on_pointer_entry(&target.focus_surface)
        {
            self.input.pending_pointer_focus = None;
            return;
        }
        if !self.shell.focus_on_hover_allowed(&target.focus_surface) {
            self.input.pending_pointer_focus = None;
            if target_root_changed {
                debug!("declined pointer focus by window hover policy");
            }
            return;
        }
        let threshold = self.input.pointer_config().focus_follows_mouse_threshold();
        if threshold == 0 {
            if !target_root_changed {
                return;
            }
        } else {
            if self.shell.is_focused_toplevel(&target.focus_surface) {
                self.input.pending_pointer_focus = None;
                return;
            }
            let target_id = target.focus_surface.id();
            if target_root_changed {
                self.input.pending_pointer_focus = Some((target_id, self.input.pointer_location));
                debug!(
                    threshold,
                    "waiting for pointer movement before changing focus"
                );
                return;
            }
            let Some((pending, origin)) = self.input.pending_pointer_focus.as_ref() else {
                return;
            };
            if *pending != target_id {
                self.input.pending_pointer_focus = None;
                return;
            }
            let delta = self.input.pointer_location - *origin;
            let distance = f64::from(threshold);
            if delta.x * delta.x + delta.y * delta.y < distance * distance {
                return;
            }
            self.input.pending_pointer_focus = None;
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
        let cursor_visibility_changed = self.input.replace_cursor_config(config);
        self.finish_cursor_visibility_change(cursor_visibility_changed);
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

    fn active_named_cursor(&self) -> Option<(CursorIcon, i32)> {
        let &CursorImageStatus::Named(icon) = self.displayed_cursor_image() else {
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

fn output_containing_pointer(
    point: Point<f64, Logical>,
    outputs: impl Iterator<Item = (String, Rectangle<i32, Logical>)>,
) -> Option<String> {
    outputs
        .filter_map(|(name, bounds)| bounds.to_f64().contains(point).then_some(name))
        .next()
}

/// whether a cursor move changes this output, including the one it leaves
fn cursor_crosses(
    bounds: Rectangle<i32, Logical>,
    from: Point<f64, Logical>,
    to: Point<f64, Logical>,
) -> bool {
    let bounds = bounds.to_f64();
    bounds.contains(from) || bounds.contains(to)
}

fn root_surface(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

#[cfg(test)]
mod pointer_snapshot_tests {
    use smithay::utils::{Logical, Point, Rectangle};

    use super::{cursor_crosses, output_containing_pointer};

    #[test]
    fn crossing_a_seam_redraws_both_outputs_and_no_third() {
        let output = |x| Rectangle::<i32, Logical>::new((x, 0).into(), (100, 100).into());
        let touched = |from: (f64, f64), to: (f64, f64)| {
            [0, 100, 200].map(|x| cursor_crosses(output(x), from.into(), to.into()))
        };
        assert_eq!(touched((99.999, 40.0), (100.0, 40.0)), [true, true, false]);
        assert_eq!(touched((200.0, 40.0), (50.0, 40.0)), [true, false, true]);
        assert_eq!(touched((10.0, 10.0), (99.999, 10.0)), [true, false, false]);
    }

    #[test]
    fn output_lookup_uses_half_open_bounds_and_allows_no_output() {
        let outputs = || {
            [
                (
                    "left".to_owned(),
                    Rectangle::<i32, Logical>::new((0, 0).into(), (100, 100).into()),
                ),
                (
                    "right".to_owned(),
                    Rectangle::<i32, Logical>::new((100, 0).into(), (100, 100).into()),
                ),
            ]
            .into_iter()
        };
        assert_eq!(
            output_containing_pointer(Point::from((99.999, 40.0)), outputs()),
            Some("left".to_owned())
        );
        assert_eq!(
            output_containing_pointer(Point::from((100.0, 40.0)), outputs()),
            Some("right".to_owned())
        );
        assert_eq!(
            output_containing_pointer(Point::from((0.0, 0.0)), std::iter::empty()),
            None
        );
    }
}
