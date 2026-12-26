use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, ButtonState, Device, Event, GestureBeginEvent,
        GestureEndEvent, GesturePinchUpdateEvent, GestureSwipeUpdateEvent, InputBackend,
        InputEvent, InputTime, KeyState, KeyboardKeyEvent, Keycode, PointerAxisEvent,
        PointerButtonEvent, PointerMotionEvent,
    },
    input::{
        keyboard::{FilterResult, KeyboardSource},
        pointer::{AxisFrame, CursorImageStatus},
    },
    reexports::wayland_server::backend::ObjectId,
    utils::{Logical, Point, SERIAL_COUNTER, Serial},
};
use tracing::{debug, info, trace};

use crate::protocol::State;

mod bindings;
mod cursor;
mod gesture;
mod repeat;
mod scroll;

pub(crate) use bindings::{
    Action, ButtonMatch, DispatchedAction, GrabRequest, HeldRepeat, LockAuthority, PairedDispatch,
    RepeatTick, dispatched_from_binding,
};
use bindings::{ShortcutState, binding_modifiers};

pub(crate) use bindings::HoldTimerUpdate;
pub(crate) use bindings::TapCandidate;
pub(crate) use bindings::binding_modifiers_for;
use cursor::{CursorHidePolicies, CursorInactivity, CursorVisibility};
pub(crate) use cursor::{CursorInactivityDeadline, CursorInactivityTimerUpdate};
use gesture::SwipeRecognizer;
pub(crate) use gesture::{GestureEnd, GestureUpdate};
pub(crate) use repeat::{BindingRepeatCancel, BindingRepeatTimerUpdate};
pub(crate) use scroll::WindowScrollFactors;
use scroll::{ScrollScaler, ScrollTicks};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InputOrigin {
    Physical,
    VirtualKeyboard,
    VirtualPointer,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum PointerButtonSource {
    Physical(String),
    Virtual(ObjectId),
}

pub(crate) struct InputState {
    shortcuts: ShortcutState,
    scroll_ticks: ScrollTicks,
    pointer_context: sweets_config::BindingContext,
    scroll_scaler: ScrollScaler,
    scroll_focus: Option<ObjectId>,
    window_scroll_factors: WindowScrollFactors,
    pointer_config: sweets_config::PointerConfig,
    recent_serials: VecDeque<(Serial, ObjectId, Instant)>,
    recent_pointer_enters: VecDeque<(Serial, ObjectId)>,
    pressed_pointer_buttons: Vec<(u32, PointerButtonSource)>,
    click_reveal: Option<u32>,
    pointer_time: InputTime,
    pub(crate) pointer_location: Point<f64, Logical>,
    pub(crate) pointer_observed: bool,
    pub(crate) pointer_focus: Option<(ObjectId, Point<f64, Logical>)>,
    pub(crate) pointer_target_root: Option<ObjectId>,
    pub(crate) pending_pointer_focus: Option<(ObjectId, Point<f64, Logical>)>,
    pub(crate) cursor_image: CursorImageStatus,
    tab_cursor: bool,
    tab_scroll: scroll::ScrollTicks,
    tab_scroll_target: Option<crate::desktop::ViewId>,
    border_resize_cursor: Option<crate::desktop::ResizeEdge>,
    cursor_visibility: CursorVisibility,
    hide_on_key_press: bool,
    inactivity: CursorInactivity,
    swipe: SwipeRecognizer,
}

const RECENT_INPUT_SERIAL_LIMIT: usize = 32;
const RECENT_INPUT_SERIAL_AGE: Duration = Duration::from_secs(10);

impl InputState {
    pub(crate) fn new(config: &sweets_config::Config) -> Self {
        let mut state = Self {
            shortcuts: ShortcutState::new(config),
            scroll_ticks: ScrollTicks::default(),
            pointer_context: sweets_config::BindingContext::All,
            scroll_scaler: ScrollScaler::default(),
            scroll_focus: None,
            window_scroll_factors: WindowScrollFactors::default(),
            pointer_config: config.pointer(),
            recent_serials: VecDeque::with_capacity(RECENT_INPUT_SERIAL_LIMIT),
            recent_pointer_enters: VecDeque::with_capacity(RECENT_INPUT_SERIAL_LIMIT),
            pressed_pointer_buttons: Vec::new(),
            click_reveal: None,
            pointer_time: InputTime::now(),
            pointer_location: (0.0, 0.0).into(),
            pointer_observed: false,
            pointer_focus: None,
            pointer_target_root: None,
            pending_pointer_focus: None,
            cursor_image: CursorImageStatus::default_named(),
            tab_cursor: false,
            tab_scroll: Default::default(),
            tab_scroll_target: None,
            border_resize_cursor: None,
            cursor_visibility: CursorVisibility::Visible,
            hide_on_key_press: config.cursor().hide_on_key_press(),
            inactivity: CursorInactivity::new(config.cursor().inactive_timeout()),
            swipe: SwipeRecognizer::new(config.gestures()),
        };
        // the cursor starts visible, so a configured timeout is already running
        state.refresh_cursor_inactivity();
        state
    }

    /// records the resize shape the border hover installed, and reports
    /// whether it replaces a different one
    pub(crate) fn set_border_resize_cursor(
        &mut self,
        edge: Option<crate::desktop::ResizeEdge>,
    ) -> bool {
        if self.border_resize_cursor == edge {
            return false;
        }
        self.border_resize_cursor = edge;
        true
    }

    /// gives up the hover shape without restoring anything, for a grab that
    /// has taken the cursor for itself
    pub(crate) fn forget_border_resize_cursor(&mut self) {
        self.border_resize_cursor = None;
    }

    pub(crate) fn record_serial(&mut self, serial: Serial, focus: ObjectId) {
        if self.recent_serials.len() == RECENT_INPUT_SERIAL_LIMIT {
            self.recent_serials.pop_front();
        }
        self.recent_serials
            .push_back((serial, focus, Instant::now()));
    }

    pub(crate) fn recognizes_serial(&self, serial: Serial, root: &ObjectId) -> bool {
        self.recent_serials.iter().any(|(known, focus, created)| {
            *known == serial
                && created.elapsed() <= RECENT_INPUT_SERIAL_AGE
                && focus.same_client_as(root)
        })
    }

    pub(crate) fn record_pointer_enter_serial(&mut self, serial: Serial, surface: ObjectId) {
        if self.recent_pointer_enters.len() == RECENT_INPUT_SERIAL_LIMIT {
            self.recent_pointer_enters.pop_front();
        }
        self.recent_pointer_enters.push_back((serial, surface));
    }

    pub(crate) fn recognizes_pointer_enter_serial(
        &self,
        serial: Serial,
        surface: &ObjectId,
    ) -> bool {
        self.recent_pointer_enters
            .iter()
            .any(|(known, entered)| *known == serial && entered.same_client_as(surface))
    }

    pub(crate) fn arm_click_reveal(&mut self, button: Option<u32>) {
        self.click_reveal = button;
    }

    pub(crate) fn take_click_reveal(&mut self, button: u32) -> bool {
        self.click_reveal.take() == Some(button)
    }

    pub(crate) fn cancel_click_reveal_for(&mut self, button: u32) {
        if self.click_reveal == Some(button) {
            self.click_reveal = None;
        }
    }

    pub(crate) fn record_pointer_button(
        &mut self,
        button: u32,
        state: ButtonState,
        source: &PointerButtonSource,
    ) -> bool {
        self.shortcuts.cancel_tap_candidate();
        self.cancel_binding_hold();
        let held = self
            .pressed_pointer_buttons
            .iter()
            .position(|(code, owner)| *code == button && owner == source);
        match state {
            ButtonState::Pressed if held.is_none() => {
                let first = !self.pointer_button_is_pressed(button);
                self.pressed_pointer_buttons.push((button, source.clone()));
                first
            }
            ButtonState::Released if let Some(index) = held => {
                self.pressed_pointer_buttons.remove(index);
                !self.pointer_button_is_pressed(button)
            }
            _ => false,
        }
    }

    pub(crate) fn pointer_button_is_pressed(&self, button: u32) -> bool {
        self.pressed_pointer_buttons
            .iter()
            .any(|(code, _)| *code == button)
    }

    pub(crate) fn pointer_button_owner(&self, button: u32) -> Option<&PointerButtonSource> {
        self.pressed_pointer_buttons
            .iter()
            .find(|(code, _)| *code == button)
            .map(|(_, owner)| owner)
    }

    pub(crate) fn pointer_buttons_from(&self, source: &PointerButtonSource) -> Vec<u32> {
        self.pressed_pointer_buttons
            .iter()
            .filter_map(|(button, owner)| (owner == source).then_some(*button))
            .collect()
    }

    pub(crate) fn virtual_pointer_button_sources(&self) -> Vec<PointerButtonSource> {
        self.pressed_pointer_buttons
            .iter()
            .filter(|(_, owner)| matches!(owner, PointerButtonSource::Virtual(_)))
            .map(|(_, owner)| owner.clone())
            .collect()
    }

    /// the release of every button held now will reach no client
    pub(crate) fn suppress_pressed_buttons(&mut self) {
        for (button, _) in &self.pressed_pointer_buttons {
            self.shortcuts.suppress_button(*button);
        }
    }

    pub(crate) fn pointer_buttons_are_pressed(&self) -> bool {
        !self.pressed_pointer_buttons.is_empty()
    }

    pub(crate) fn record_pointer_time(&mut self, time: InputTime) {
        self.pointer_time = time;
    }

    pub(crate) fn record_scroll_frame(&mut self, frame: &AxisFrame) {
        self.record_pointer_time(frame.time);
        self.scroll_scaler.record_source(frame.source);
    }

    pub(crate) fn pointer_time(&self) -> InputTime {
        self.pointer_time
    }

    pub(crate) fn replace_bindings(&mut self, config: &sweets_config::Config) {
        self.shortcuts.replace_bindings(config);
        self.forget_scroll_ticks();
    }

    /// whether the running swipe could enter the wrong mode under this configuration
    pub(crate) fn swipe_mode_is_stale(&self, config: &sweets_config::Config) -> bool {
        self.swipe.may_enter_mode() && !self.shortcuts.keeps_mode_positions(config)
    }

    pub(crate) fn replace_gestures(&mut self, config: &sweets_config::GestureConfig) {
        self.swipe.replace_config(config);
    }

    pub(crate) fn begin_swipe(
        &mut self,
        fingers: u32,
        modifiers: sweets_config::BindingModifiers,
        time: u32,
    ) -> bool {
        self.swipe.begin(fingers, modifiers, time)
    }

    pub(crate) fn update_swipe(&mut self, delta: Point<f64, Logical>, time: u32) -> GestureUpdate {
        self.swipe.update(delta, time)
    }

    pub(crate) fn end_swipe(&mut self, cancelled: bool, time: u32) -> GestureEnd {
        self.swipe.end(cancelled, time)
    }

    pub(crate) fn cancel_swipe(&mut self) -> GestureEnd {
        self.swipe
            .end(true, smithay::backend::input::InputTime::now().millis())
    }

    /// name of the active binding mode, absent for the default set
    pub(crate) fn binding_mode(&self) -> Option<&str> {
        self.shortcuts.mode_name()
    }

    pub(crate) fn set_binding_mode(&mut self, index: sweets_config::BindingModeIndex) -> bool {
        let changed = self.shortcuts.set_mode(index);
        if changed {
            self.forget_scroll_ticks();
        }
        changed
    }

    pub(crate) fn reset_binding_mode(&mut self) -> bool {
        let changed = self.shortcuts.reset_mode();
        if changed {
            self.forget_scroll_ticks();
        }
        changed
    }

    /// the binding a held key is repeating, if any
    pub(crate) fn held_binding_repeat(&self) -> Option<HeldRepeat> {
        self.shortcuts.held_repeat()
    }

    pub(crate) fn cancel_binding_repeat(&mut self, reason: BindingRepeatCancel) -> bool {
        self.shortcuts.cancel_repeat(reason)
    }

    pub(crate) fn cancel_binding_hold(&mut self) {
        self.shortcuts.hold.cancel();
    }

    pub(crate) fn hold_candidate(
        &self,
    ) -> Option<(TapCandidate, Option<sweets_config::BindingModifiers>)> {
        self.shortcuts
            .hold
            .pending()
            .map(|hold| (hold.context, hold.modifiers))
    }

    pub(crate) fn take_hold_timer_update(&mut self) -> HoldTimerUpdate {
        self.shortcuts.hold.take_update()
    }

    pub(crate) fn binding_hold_tick(&mut self, revision: u64) -> Option<DispatchedAction> {
        self.shortcuts.hold_tick(revision, Instant::now())
    }

    pub(crate) fn tap_candidate(&self) -> Option<TapCandidate> {
        self.shortcuts.tap_candidate()
    }

    pub(crate) fn cancel_tap_candidate(&mut self) {
        self.shortcuts.cancel_tap_candidate();
    }

    pub(crate) fn take_release_action(&mut self) -> Option<DispatchedAction> {
        self.shortcuts.take_release_action()
    }

    pub(crate) fn replace_key_repeat(&mut self, config: &sweets_config::KeyboardConfig) {
        self.shortcuts
            .replace_key_repeat(repeat::KeyRepeat::from_config(config));
    }

    pub(crate) fn take_binding_repeat_timer_update(&mut self) -> BindingRepeatTimerUpdate {
        self.shortcuts.take_repeat_timer_update()
    }

    pub(crate) fn binding_repeat_tick(&mut self, revision: u64) -> RepeatTick {
        self.shortcuts.repeat_tick(revision, Instant::now())
    }

    pub(crate) fn pointer_config(&self) -> sweets_config::PointerConfig {
        self.pointer_config
    }

    pub(crate) fn replace_pointer_config(&mut self, config: sweets_config::PointerConfig) -> bool {
        self.pointer_config = config;
        self.pending_pointer_focus = None;
        self.apply_cursor_visibility_policy()
    }

    pub(crate) fn replace_cursor_config(&mut self, config: &sweets_config::CursorConfig) -> bool {
        self.hide_on_key_press = config.hide_on_key_press();
        self.inactivity.replace_timeout(config.inactive_timeout());
        let changed = self.apply_cursor_visibility_policy();
        // timeout value change alters the registration without changing
        // visibility, so the refresh cannot ride on that result alone
        self.refresh_cursor_inactivity();
        changed
    }

    pub(crate) fn cursor_hidden(&self) -> bool {
        self.cursor_visibility.is_hidden()
    }

    pub(crate) fn cursor_visibility_log_name(&self) -> &'static str {
        self.cursor_visibility.log_name()
    }

    pub(crate) fn hide_cursor(&mut self) -> bool {
        self.replace_cursor_visibility(CursorVisibility::manually_hidden())
    }

    pub(crate) fn show_cursor(&mut self) -> bool {
        self.inactivity.restart();
        self.replace_cursor_visibility(CursorVisibility::Visible)
    }

    pub(crate) fn apply_follow_cursor_visibility(&mut self) -> bool {
        let visibility = self
            .cursor_visibility
            .after_follow(self.pointer_config.hide_when_following());
        self.replace_cursor_visibility(visibility)
    }

    pub(crate) fn hide_cursor_after_key_press(&mut self) -> bool {
        let visibility = self
            .cursor_visibility
            .after_key_press(self.hide_on_key_press);
        self.replace_cursor_visibility(visibility)
    }

    pub(crate) fn hide_cursor_after_inactivity(&mut self) -> bool {
        let visibility = self
            .cursor_visibility
            .after_inactivity(self.inactivity.is_enabled());
        self.replace_cursor_visibility(visibility)
    }

    pub(crate) fn take_cursor_inactivity_timer_update(&mut self) -> CursorInactivityTimerUpdate {
        self.inactivity.take_update()
    }

    pub(crate) fn handle_cursor_inactivity_timeout(
        &mut self,
        revision: u64,
        now: Instant,
    ) -> CursorInactivityDeadline {
        self.inactivity.handle_timeout(revision, now)
    }

    pub(crate) fn reveal_cursor_after_pointer_activity(&mut self, origin: InputOrigin) -> bool {
        if origin == InputOrigin::Physical {
            self.inactivity.record_activity(Instant::now());
        }
        let visibility = self.cursor_visibility.after_pointer_activity(origin);
        self.replace_cursor_visibility(visibility)
    }

    fn apply_cursor_visibility_policy(&mut self) -> bool {
        let visibility = self
            .cursor_visibility
            .after_policy_change(CursorHidePolicies {
                follow: self.pointer_config.hide_when_following(),
                key_press: self.hide_on_key_press,
                inactivity: self.inactivity.is_enabled(),
            });
        self.replace_cursor_visibility(visibility)
    }

    fn refresh_cursor_inactivity(&mut self) {
        self.inactivity.refresh(!self.cursor_visibility.is_hidden());
    }

    fn replace_cursor_visibility(&mut self, visibility: CursorVisibility) -> bool {
        if self.cursor_visibility == visibility {
            return false;
        }
        self.cursor_visibility = visibility;
        // a hidden cursor has nothing left to wait for. revealed one restarts
        self.refresh_cursor_inactivity();
        true
    }

    pub(crate) fn clear_suppressed_input(&mut self) {
        self.shortcuts.clear_suppressed_input();
        self.scroll_ticks.reset();
    }

    pub(crate) fn retire_paired_release(&mut self, key: Keycode) -> bool {
        self.shortcuts.retire_paired_release(key)
    }

    /// resolves one mouse button press against configured bindings
    pub(crate) fn match_pointer_button(
        &mut self,
        button: u32,
        modifiers: &smithay::input::keyboard::ModifiersState,
        locked: bool,
        over_tab: bool,
    ) -> Option<ButtonMatch> {
        self.shortcuts.match_button(
            button,
            binding_modifiers(modifiers),
            locked,
            self.pointer_context,
            over_tab,
            Instant::now(),
        )
    }

    pub(crate) fn set_tab_cursor(
        &mut self,
        hovered: bool,
        member: Option<crate::desktop::ViewId>,
    ) -> bool {
        let changed = self.tab_cursor != hovered;
        self.tab_cursor = hovered;
        if self.tab_scroll_target != member {
            self.forget_tab_scroll();
            self.tab_scroll_target = member;
        }
        changed
    }
    pub(crate) fn forget_tab_scroll(&mut self) {
        self.tab_scroll.reset();
    }

    pub(crate) fn tab_scroll_direction(
        &mut self,
        frame: &smithay::input::pointer::AxisFrame,
    ) -> Option<crate::desktop::CycleDirection> {
        self.tab_scroll
            .accumulate(frame)
            .map(|direction| match direction {
                sweets_config::ScrollDirection::Down | sweets_config::ScrollDirection::Right => {
                    crate::desktop::CycleDirection::Next
                }
                sweets_config::ScrollDirection::Up | sweets_config::ScrollDirection::Left => {
                    crate::desktop::CycleDirection::Previous
                }
            })
    }
    pub(crate) fn suppress_button(&mut self, button: u32) {
        self.shortcuts.suppress_button(button);
    }
    pub(crate) fn button_is_suppressed(&self, button: u32) -> bool {
        self.shortcuts.button_is_suppressed(button)
    }
    pub(crate) fn release_suppressed_button(&mut self, button: u32) -> bool {
        self.shortcuts.release_suppressed_button(button)
    }

    /// whether scrolling under the active modifiers belongs to Sweets
    pub(crate) fn scroll_is_bound(
        &self,
        modifiers: &smithay::input::keyboard::ModifiersState,
        locked: bool,
    ) -> bool {
        self.shortcuts
            .scroll_is_bound(binding_modifiers(modifiers), locked, self.pointer_context)
    }

    /// resolves the detent, if any, that a consumed axis frame completed
    pub(crate) fn match_scroll(
        &mut self,
        frame: &AxisFrame,
        modifiers: &smithay::input::keyboard::ModifiersState,
        locked: bool,
    ) -> Option<DispatchedAction> {
        let direction = self.scroll_ticks.accumulate(frame)?;
        self.shortcuts.match_scroll(
            direction,
            binding_modifiers(modifiers),
            locked,
            self.pointer_context,
            Instant::now(),
        )
    }

    pub(crate) fn scroll_focus_matches(&self, focus: &Option<ObjectId>) -> bool {
        &self.scroll_focus == focus
    }

    /// updates the cached recipient rule only on a real protocol focus change
    pub(crate) fn set_scroll_focus(
        &mut self,
        focus: Option<ObjectId>,
        factors: WindowScrollFactors,
    ) {
        if self.scroll_focus != focus {
            self.scroll_focus = focus;
            self.window_scroll_factors = factors;
            self.scroll_scaler.reset();
        }
    }

    /// scales a frame the bindings declined, for delivery to a client
    pub(crate) fn scale_scroll(
        &mut self,
        frame: AxisFrame,
        device_factor: sweets_config::ScrollFactor,
        native: bool,
    ) -> AxisFrame {
        if !native {
            self.scroll_scaler.reset();
            return frame;
        }
        let window_factor = self.window_scroll_factors.for_source(frame.source);
        self.scroll_scaler
            .scale(frame, device_factor, window_factor)
    }

    pub(crate) fn uses_desktop_pointer_context(&self) -> bool {
        self.shortcuts.uses_desktop_pointer_context()
    }

    pub(crate) fn set_pointer_context(&mut self, context: sweets_config::BindingContext) {
        if self.pointer_context != context {
            self.scroll_ticks.reset();
            self.pointer_context = context;
        }
    }

    pub(crate) fn forget_scroll_ticks(&mut self) {
        self.scroll_ticks.reset();
    }

    pub(crate) fn cancel_pending_shortcut_sequence(&mut self) {
        self.shortcuts.cancel_pending_sequence();
    }

    fn filter_shortcut(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: &smithay::input::keyboard::ModifiersState,
        keysym: smithay::input::keyboard::KeysymHandle<'_>,
        locked: bool,
        shortcuts_inhibited: bool,
    ) -> FilterResult<Option<DispatchedAction>> {
        if locked {
            self.shortcuts
                .filter_locked(keycode, key_state, modifiers, keysym)
        } else {
            self.shortcuts
                .filter(keycode, key_state, modifiers, keysym, shortcuts_inhibited)
        }
    }

    fn intercept_switcher_key(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        keysym: u32,
        switcher_open: bool,
    ) -> Option<DispatchedAction> {
        self.shortcuts
            .intercept_switcher_key(keycode, key_state, keysym, switcher_open)
    }
}

/// dispatches a native event, scroll_factor belongs to the device that
/// produced it and matters only for an axis event
pub(crate) fn handle_native_event<I: InputBackend>(
    state: &mut State,
    event: InputEvent<I>,
    scroll_factor: sweets_config::ScrollFactor,
) -> Option<DispatchedAction> {
    handle_event_with_transform(state, event, None, scroll_factor)
}

pub(crate) fn handle_nested_event<I: InputBackend>(
    state: &mut State,
    event: InputEvent<I>,
    transform: smithay::utils::Transform,
) -> Option<DispatchedAction> {
    handle_event_with_transform(
        state,
        event,
        Some(transform),
        sweets_config::ScrollFactor::DEFAULT,
    )
}

fn handle_event_with_transform<I: InputBackend>(
    state: &mut State,
    event: InputEvent<I>,
    transform: Option<smithay::utils::Transform>,
    scroll_factor: sweets_config::ScrollFactor,
) -> Option<DispatchedAction> {
    if matches!(
        &event,
        InputEvent::Keyboard { .. }
            | InputEvent::PointerMotion { .. }
            | InputEvent::PointerMotionAbsolute { .. }
            | InputEvent::PointerButton { .. }
            | InputEvent::PointerAxis { .. }
            | InputEvent::GestureSwipeBegin { .. }
            | InputEvent::GestureSwipeUpdate { .. }
            | InputEvent::GestureSwipeEnd { .. }
            | InputEvent::GesturePinchBegin { .. }
            | InputEvent::GesturePinchUpdate { .. }
            | InputEvent::GesturePinchEnd { .. }
            | InputEvent::GestureHoldBegin { .. }
            | InputEvent::GestureHoldEnd { .. }
    ) {
        state.notify_user_activity(InputOrigin::Physical);
    }
    match event {
        InputEvent::Keyboard { event } => handle_keyboard_event::<I>(state, event),
        InputEvent::PointerMotion { event } => {
            state.pointer_motion_relative(
                event.delta(),
                event.delta_unaccel(),
                event.time(),
                InputOrigin::Physical,
            );
            None
        }
        InputEvent::PointerMotionAbsolute { event } => {
            if let Some((origin, size)) = state.pointer_absolute_space() {
                let location = if let Some(transform) = transform {
                    let input_size = transform.invert().transform_size(size);
                    transformed_absolute_point(
                        event.position_transformed(input_size),
                        size,
                        transform,
                    ) + origin.to_f64()
                } else {
                    event.position_transformed(size) + origin.to_f64()
                };
                state.pointer_motion_absolute(location, event.time(), InputOrigin::Physical);
            }
            None
        }
        InputEvent::PointerButton { event } => {
            state.record_focus_input();
            state.pointer_button(
                event.button_code(),
                event.state(),
                event.time(),
                &PointerButtonSource::Physical(event.device().id()),
            )
        }
        InputEvent::PointerAxis { event } => state.pointer_axis(
            axis_frame::<I>(&event),
            InputOrigin::Physical,
            scroll_factor,
            transform.is_none(),
        ),
        InputEvent::GestureSwipeBegin { event } => {
            state.pointer_gesture_swipe_begin(event.fingers(), event.time());
            None
        }
        InputEvent::GestureSwipeUpdate { event } => {
            state.pointer_gesture_swipe_update(event.delta(), event.time());
            None
        }
        InputEvent::GestureSwipeEnd { event } => {
            state.pointer_gesture_swipe_end(event.cancelled(), event.time());
            None
        }
        InputEvent::GesturePinchBegin { event } => {
            state.pointer_gesture_pinch_begin(event.fingers(), event.time());
            None
        }
        InputEvent::GesturePinchUpdate { event } => {
            state.pointer_gesture_pinch_update(
                event.delta(),
                event.scale(),
                event.rotation(),
                event.time(),
            );
            None
        }
        InputEvent::GesturePinchEnd { event } => {
            state.pointer_gesture_pinch_end(event.cancelled(), event.time());
            None
        }
        InputEvent::GestureHoldBegin { event } => {
            state.pointer_gesture_hold_begin(event.fingers(), event.time());
            None
        }
        InputEvent::GestureHoldEnd { event } => {
            state.pointer_gesture_hold_end(event.cancelled(), event.time());
            None
        }
        InputEvent::DeviceRemoved { device } => {
            state.input_state().cancel_binding_hold();
            keyboard_device_removed(state, &device);
            state.pointer_device_removed();
            None
        }
        _ => None,
    }
}

fn transformed_absolute_point(
    point: Point<f64, Logical>,
    output_size: smithay::utils::Size<i32, Logical>,
    transform: smithay::utils::Transform,
) -> Point<f64, Logical> {
    let input_size = transform.invert().transform_size(output_size).to_f64();
    transform.transform_point_in(point, &input_size)
}

fn axis_frame<I: InputBackend>(event: &I::PointerAxisEvent) -> AxisFrame {
    let mut frame = AxisFrame::new(event.time()).source(event.source());
    for axis in [Axis::Horizontal, Axis::Vertical] {
        frame = frame.relative_direction(axis, event.relative_direction(axis));
        let amount_v120 = event.amount_v120(axis);
        let amount = event
            .amount(axis)
            .or_else(|| amount_v120.map(|amount| amount * 15.0 / 120.0));
        if let Some(amount) = amount {
            frame = frame.value(axis, amount);
        }
        if let Some(amount) = amount_v120 {
            frame = frame.v120(axis, amount.round() as i32);
        }
        if event.source() == AxisSource::Finger && event.amount(axis) == Some(0.0) {
            frame = frame.stop(axis);
        }
    }
    frame
}

pub(crate) fn keyboard_device_removed(state: &mut State, device: &impl Device) {
    if device.has_capability(smithay::backend::input::DeviceCapability::Keyboard) {
        finish_paired_keys(state, Some(&device.id()));
    }
}

pub(crate) fn finish_paired_keys(state: &mut State, device: Option<&str>) {
    let releases = state.input_state().shortcuts.finish_paired_inputs(device);
    let keyboard = state.keyboard();
    let mut modifiers_changed = false;
    for (key, action) in releases {
        debug!(
            ?key,
            "finished paired binding after losing its physical key"
        );
        if let Some(((), changed)) = keyboard.input_intercept(
            KeyboardSource::MAIN,
            state,
            key,
            KeyState::Released,
            |_, _, _| (),
        ) {
            state.input_state().retire_paired_release(key);
            modifiers_changed |= changed;
        }
        state.queue_action(action);
    }
    if modifiers_changed && !keyboard.is_grabbed() {
        keyboard.advertise_modifier_state(state);
    }
}

fn handle_keyboard_event<I: InputBackend>(
    state: &mut State,
    event: I::KeyboardKeyEvent,
) -> Option<DispatchedAction> {
    state.restore_physical_keyboard_after_virtual("physical-input");
    let keycode = event.key_code();
    let key_state = event.state();
    if key_state == KeyState::Pressed {
        state.hide_cursor_after_key_press();
        state.record_focus_input();
        state.note_bindings_overlay_input();
    }
    let time = event.time();
    let keyboard = state.keyboard();
    let serial = SERIAL_COUNTER.next_serial();
    let shortcuts_inhibited = state.shortcuts_inhibited_for_keyboard_focus();
    if let Some(focus) = keyboard.current_focus()
        && let Some(surface_id) = focus.surface_id()
    {
        state.input_state().record_serial(serial, surface_id);
    }

    trace!(
        ?keycode,
        ?key_state,
        pressed_keys = event.count(),
        "keyboard key"
    );

    if keyboard.is_grabbed() && state.recent_windows_is_open() {
        state.cancel_recent_windows(crate::switcher::SwitcherCancel::KeyboardGrab);
    }
    state.refresh_binding_hold(true);
    let previous_modifiers = keyboard.modifier_state();
    let outcome = keyboard.input(
        state,
        keycode,
        key_state,
        serial,
        time,
        move |state, modifiers, keysym| {
            if state.ipc_pick_active()
                && !state.is_session_locked()
                && key_state == KeyState::Pressed
                && keysym.modified_sym().raw() == xkbcommon::xkb::keysyms::KEY_Escape
            {
                state.input_state().shortcuts.suppress_modal_key(keycode);
                state.cancel_ipc_pick();
                return FilterResult::Intercept(None);
            }
            let switcher_open = state.recent_windows_is_open();
            if let Some(action) = state.input_state().intercept_switcher_key(
                keycode,
                key_state,
                keysym.modified_sym().raw(),
                switcher_open,
            ) {
                return FilterResult::Intercept(Some(action));
            }
            let overview_keysym = keysym.modified_sym().raw();
            let hint_key = state.overview_hint_key(overview_keysym, &keysym, modifiers);
            let locked = state.is_session_locked();
            let decision = state.input_state().filter_shortcut(
                keycode,
                key_state,
                modifiers,
                keysym,
                locked,
                shortcuts_inhibited,
            );
            if state.ipc_pick_active() && !state.is_session_locked() {
                if matches!(decision, FilterResult::Forward) && key_state == KeyState::Pressed {
                    state.input_state().shortcuts.suppress_modal_key(keycode);
                    return FilterResult::Intercept(None);
                }
                if matches!(decision, FilterResult::Intercept(Some(_))) {
                    state.cancel_ipc_pick();
                }
            }
            if matches!(decision, FilterResult::Forward) && state.overview_withholds_keyboard() {
                let can_close = state.overview_open();
                return state.input_state().shortcuts.intercept_overview_key(
                    keycode,
                    key_state,
                    overview_keysym,
                    can_close,
                    hint_key,
                );
            }
            if matches!(decision, FilterResult::Forward)
                && state.route_physical_key_delivery(keycode, key_state, serial, time)
            {
                FilterResult::Intercept(None)
            } else {
                decision
            }
        },
    );
    if outcome.is_some()
        && previous_modifiers != keyboard.modifier_state()
        && !keyboard.is_grabbed()
    {
        // A new focus can inherit modifiers whose releases the filter consumes.
        keyboard.advertise_modifier_state(state);
    }
    let paired_release = if key_state == KeyState::Released {
        state.input_state().shortcuts.finish_paired_key(keycode)
    } else {
        state
            .input_state()
            .shortcuts
            .set_paired_press_device(keycode, || event.device().id());
        None
    };
    let action = outcome
        .flatten()
        .or(paired_release)
        .or_else(|| state.input_state().take_release_action());
    if let Some(dispatched) = &action {
        info!(action = dispatched.log_name(), "shortcut matched");
    }
    action
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Point, Size, Transform};

    use super::transformed_absolute_point;

    #[test]
    fn transformed_absolute_coordinates_round_trip() {
        let source_size: Size<i32, Logical> = (1920, 1080).into();
        let point: Point<f64, Logical> = (211.25, 347.75).into();
        for transform in [
            Transform::Normal,
            Transform::_90,
            Transform::_180,
            Transform::_270,
            Transform::Flipped,
            Transform::Flipped90,
            Transform::Flipped180,
            Transform::Flipped270,
        ] {
            let output_size = transform.transform_size(source_size);
            let transformed = transformed_absolute_point(point, output_size, transform);
            // reflections are self-inverse in coordinate space. Smithay's
            // `invert()` swaps their angle labels for buffer-transform
            // composition, which is not the inverse needed by this point test
            let inverse = match transform {
                Transform::_90 => Transform::_270,
                Transform::_270 => Transform::_90,
                transform => transform,
            };
            let restored = transformed_absolute_point(transformed, source_size, inverse);
            assert!(
                (restored.x - point.x).abs() < f64::EPSILON
                    && (restored.y - point.y).abs() < f64::EPSILON,
                "{transform:?}: {point:?} -> {transformed:?} -> {restored:?}"
            );
        }
    }
}
