use smithay::{
    backend::input::InputTime,
    reexports::wayland_server::{Client, Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point},
};

use super::State;

mod constraints;
mod gestures;
mod swipe;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GestureKind {
    Swipe,
    Pinch(sweets_config::PinchFactor),
    Hold,
}

#[derive(Clone)]
struct ActiveConstraint {
    surface: WlSurface,
    origin: Point<f64, Logical>,
    cursor_hint: Option<Point<f64, Logical>>,
}

#[derive(Clone, Copy, Debug)]
struct DeferredConstraintCleanup {
    hint: Option<Point<f64, Logical>>,
    time: InputTime,
    repair: bool,
}

#[derive(Clone, Copy)]
pub(in crate::protocol) enum PointerSuspension {
    Grab = 1,
    NativeSession = 1 << 1,
    SessionLock = 1 << 2,
    Topology = 1 << 3,
    Picker = 1 << 4,
}

#[derive(Default)]
struct PointerSuspensions(u8);

impl PointerSuspensions {
    fn suspend(&mut self, reason: PointerSuspension) -> bool {
        let was_active = self.0 == 0;
        self.0 |= reason as u8;
        was_active
    }

    fn resume(&mut self, reason: PointerSuspension) -> bool {
        let flag = reason as u8;
        let was_suspended = self.0 & flag != 0;
        self.0 &= !flag;
        was_suspended && self.0 == 0
    }

    fn is_active(&self) -> bool {
        self.0 == 0
    }
}

#[derive(Default)]
pub(in crate::protocol) struct PointerExtensionState {
    active_constraint: Option<ActiveConstraint>,
    gesture: Option<GestureKind>,
    suspensions: PointerSuspensions,
    reconciling: bool,
    pointer_focus_dispatch_time: Option<InputTime>,
    deferred_constraint_cleanup: Option<DeferredConstraintCleanup>,
    compositor_swipe_output: Option<String>,
    compositor_swipe: Option<CompositorSwipe>,
}

enum CompositorSwipe {
    Overview(crate::animation::TransitionGeneration),
    Workspace {
        generation: crate::animation::TransitionGeneration,
        direction: crate::desktop::CycleDirection,
    },
    Strip(crate::desktop::StripGesture),
    Discrete {
        fired: bool,
    },
    Unavailable,
}

impl PointerExtensionState {
    fn begin_pointer_focus_dispatch(&mut self, time: InputTime) {
        debug_assert!(self.pointer_focus_dispatch_time.is_none());
        self.pointer_focus_dispatch_time = Some(time);
    }

    fn defer_constraint_hint(&mut self, hint: Point<f64, Logical>) -> bool {
        let Some(time) = self.pointer_focus_dispatch_time else {
            return false;
        };
        let cleanup = self
            .deferred_constraint_cleanup
            .get_or_insert(DeferredConstraintCleanup {
                hint: None,
                time,
                repair: false,
            });
        debug_assert!(cleanup.hint.is_none());
        cleanup.hint.get_or_insert(hint);
        true
    }

    fn defer_constraint_repair(&mut self) -> bool {
        let Some(time) = self.pointer_focus_dispatch_time else {
            return false;
        };
        self.deferred_constraint_cleanup
            .get_or_insert(DeferredConstraintCleanup {
                hint: None,
                time,
                repair: false,
            })
            .repair = true;
        true
    }

    fn finish_pointer_focus_dispatch(&mut self) -> Option<DeferredConstraintCleanup> {
        debug_assert!(self.pointer_focus_dispatch_time.is_some());
        self.pointer_focus_dispatch_time = None;
        self.deferred_constraint_cleanup.take()
    }
}

impl State {
    pub(in crate::protocol::input) fn begin_pointer_focus_dispatch(&mut self, time: InputTime) {
        self.pointer_extensions.begin_pointer_focus_dispatch(time);
    }

    pub(in crate::protocol::input) fn finish_pointer_focus_dispatch(&mut self) {
        let Some(cleanup) = self.pointer_extensions.finish_pointer_focus_dispatch() else {
            return;
        };
        if let Some(hint) = cleanup.hint {
            self.move_pointer(hint, cleanup.time);
        }
        if cleanup.repair {
            self.repair_pointer();
        }
    }

    pub(crate) fn cancel_x11_client_pointer_interactions(&mut self, client: &Client) {
        let time = InputTime::now();
        let constraint_owned = self
            .pointer_extensions
            .active_constraint
            .as_ref()
            .and_then(|active| active.surface.client())
            .as_ref()
            == Some(client);
        if constraint_owned {
            self.deactivate_pointer_constraint(time, false);
        }
        let focus_owned = self
            .pointer()
            .current_focus()
            .and_then(|focus| focus.wl_surface_owned())
            .and_then(|surface| surface.client())
            .as_ref()
            == Some(client);
        if focus_owned {
            self.cancel_pointer_gesture(time);
        }
    }

    pub(in crate::protocol::input) fn pointer_gesture_owns_input(&self) -> bool {
        self.pointer_extensions.gesture.is_some()
            || self.pointer_extensions.compositor_swipe.is_some()
    }

    pub(in crate::protocol) fn pointer_interactions_suspended(&self) -> bool {
        !self.pointer_extensions.suspensions.is_active()
    }

    pub(in crate::protocol) fn suspend_pointer_interactions(
        &mut self,
        reason: PointerSuspension,
        time: InputTime,
    ) {
        self.cancel_hot_corner_dwell();
        self.input.pending_pointer_focus = None;
        self.cancel_compositor_swipe();
        if self.shell.workspace_is_driven() && self.settle_visual_presentation() {
            self.redraw_requested = true;
        }
        if self.pointer_extensions.suspensions.suspend(reason) {
            self.cancel_pointer_gesture(time);
            self.deactivate_pointer_constraint(time, true);
        }
    }

    pub(in crate::protocol) fn resume_pointer_interactions(
        &mut self,
        reason: PointerSuspension,
        time: InputTime,
    ) {
        if self.pointer_extensions.suspensions.resume(reason) {
            self.refresh_pointer_constraint(time);
        }
    }

    pub(in crate::protocol) fn pointer_focus_will_change(&mut self) {
        self.pointer_extensions.gesture = None;
    }

    pub(in crate::protocol) fn pointer_surface_destroyed(&mut self, surface: &WlSurface) {
        let constrained = self
            .pointer_extensions
            .active_constraint
            .as_ref()
            .is_some_and(|active| active.surface == *surface);
        if constrained {
            self.deactivate_pointer_constraint(InputTime::now(), false);
        }
    }

    pub(crate) fn suspend_native_pointer_interactions(&mut self) {
        self.clear_drag_scroll();
        self.suspend_pointer_interactions(PointerSuspension::NativeSession, InputTime::now());
    }

    pub(crate) fn resume_native_pointer_interactions(&mut self) {
        self.resume_pointer_interactions(PointerSuspension::NativeSession, InputTime::now());
    }

    pub(crate) fn pointer_device_removed(&mut self) {
        self.cancel_strip_pan();
        self.cancel_compositor_swipe();
        self.cancel_pointer_gesture(InputTime::now());
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::input::InputTime;
    use smithay::utils::{Logical, Point};

    use super::{PointerExtensionState, PointerSuspension, PointerSuspensions};

    #[test]
    fn lifecycle_suspensions_compose_without_early_reactivation() {
        let mut suspensions = PointerSuspensions::default();
        assert!(suspensions.is_active());

        assert!(suspensions.suspend(PointerSuspension::NativeSession));
        assert!(!suspensions.suspend(PointerSuspension::SessionLock));
        assert!(!suspensions.resume(PointerSuspension::NativeSession));
        assert!(!suspensions.is_active());
        assert!(suspensions.resume(PointerSuspension::SessionLock));
        assert!(suspensions.is_active());

        assert!(suspensions.suspend(PointerSuspension::Picker));
        assert!(!suspensions.suspend(PointerSuspension::Grab));
        assert!(!suspensions.resume(PointerSuspension::Picker));
        assert!(!suspensions.is_active());
        assert!(suspensions.resume(PointerSuspension::Grab));
    }

    #[test]
    fn constraint_cleanup_defers_only_during_pointer_focus_dispatch_and_drains_once() {
        let mut state = PointerExtensionState::default();
        let hint: Point<f64, Logical> = (30.0, 40.0).into();

        assert!(!state.defer_constraint_hint(hint));
        assert!(!state.defer_constraint_repair());

        state.begin_pointer_focus_dispatch(InputTime::from_millis(42));
        assert!(state.defer_constraint_hint(hint));
        assert!(state.defer_constraint_repair());

        let cleanup = state
            .finish_pointer_focus_dispatch()
            .expect("focus dispatch must retain deferred constraint cleanup");
        assert_eq!(cleanup.hint, Some(hint));
        assert_eq!(cleanup.time, InputTime::from_millis(42));
        assert!(cleanup.repair);
        assert!(state.deferred_constraint_cleanup.is_none());
    }
}
