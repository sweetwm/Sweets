use smithay::{
    input::pointer::{GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent},
    utils::{Logical, Point, SERIAL_COUNTER},
};

use super::{CompositorSwipe, GestureKind};
use crate::{
    input::{DispatchedAction, GestureEnd, GestureUpdate, action_from_binding},
    protocol::State,
};

impl State {
    pub(crate) fn pointer_gesture_swipe_begin(&mut self, fingers: u32, time: u32) {
        self.update_pointer_focus(time);
        self.cancel_compositor_swipe();
        self.cancel_pointer_gesture(time);
        let eligible = !self.is_session_locked()
            && !self.pointer().is_grabbed()
            && !self.shortcuts_inhibited_for_keyboard_focus()
            && !self.shell.special_workspace_active();
        let modifiers = crate::input::binding_modifiers_for(&self.keyboard.modifier_state());
        if eligible && self.input.begin_swipe(fingers, modifiers, time) {
            self.pointer_extensions.compositor_swipe_output = self.pointer_output_name();
            return;
        }
        self.forward_pointer_gesture_swipe_begin(fingers, time);
    }

    fn forward_pointer_gesture_swipe_begin(&mut self, fingers: u32, time: u32) {
        self.begin_pointer_gesture(GestureKind::Swipe, time, |state, pointer| {
            pointer.gesture_swipe_begin(
                state,
                &GestureSwipeBeginEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time,
                    fingers,
                },
            );
        });
    }

    pub(crate) fn pointer_gesture_swipe_update(&mut self, delta: Point<f64, Logical>, time: u32) {
        match self.input.update_swipe(delta, time) {
            GestureUpdate::None => {}
            GestureUpdate::Forward {
                fingers,
                begin_time,
                delta,
            } => {
                self.pointer_extensions.compositor_swipe_output = None;
                self.forward_pointer_gesture_swipe_begin(fingers, begin_time);
                if self.pointer_extensions.gesture == Some(GestureKind::Swipe) {
                    let pointer = self.pointer();
                    pointer.gesture_swipe_update(self, &GestureSwipeUpdateEvent { time, delta });
                }
            }
            GestureUpdate::Owned {
                binding,
                direction,
                newly_locked,
                distance,
                progress,
                settings,
            } => {
                if newly_locked {
                    self.begin_owned_swipe(&binding, direction, settings);
                }
                self.update_owned_swipe(&binding, direction, distance, progress, settings);
                return;
            }
        }
        if self.pointer_extensions.gesture == Some(GestureKind::Swipe) {
            let pointer = self.pointer();
            pointer.gesture_swipe_update(self, &GestureSwipeUpdateEvent { time, delta });
        }
    }

    pub(crate) fn pointer_gesture_swipe_end(&mut self, cancelled: bool, time: u32) {
        match self.input.end_swipe(cancelled) {
            GestureEnd::None => {}
            GestureEnd::Forward {
                fingers,
                begin_time,
            } => {
                self.pointer_extensions.compositor_swipe_output = None;
                self.forward_pointer_gesture_swipe_begin(fingers, begin_time);
            }
            end @ GestureEnd::Owned { .. } => {
                self.finish_owned_swipe(end);
                return;
            }
        }
        if self.take_pointer_gesture(GestureKind::Swipe) {
            let pointer = self.pointer();
            pointer.gesture_swipe_end(
                self,
                &GestureSwipeEndEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time,
                    cancelled,
                },
            );
        }
    }

    fn begin_owned_swipe(
        &mut self,
        binding: &sweets_config::GestureBinding,
        direction: sweets_config::GestureDirection,
        settings: sweets_config::GestureSettings,
    ) {
        let Some(output) = self.pointer_extensions.compositor_swipe_output.as_deref() else {
            self.pointer_extensions.compositor_swipe = Some(CompositorSwipe::Unavailable);
            return;
        };
        let execution = match binding.action() {
            sweets_config::GestureAction::Workspace => {
                let Some(current) = self.shell.workspace_on_output(output) else {
                    self.pointer_extensions.compositor_swipe = Some(CompositorSwipe::Unavailable);
                    return;
                };
                let forward = matches!(
                    direction,
                    sweets_config::GestureDirection::Left | sweets_config::GestureDirection::Up
                ) == settings.natural();
                let number = if forward {
                    current.number().checked_add(1)
                } else {
                    current.number().checked_sub(1)
                };
                let Some(target) = number.and_then(crate::desktop::WorkspaceId::from_number) else {
                    self.pointer_extensions.compositor_swipe = Some(CompositorSwipe::Unavailable);
                    return;
                };
                let Some(generation) = self.shell.begin_driven_workspace_on(output, target) else {
                    self.pointer_extensions.compositor_swipe = Some(CompositorSwipe::Unavailable);
                    return;
                };
                CompositorSwipe::Workspace { generation, target }
            }
            sweets_config::GestureAction::ScrollStrip => self
                .shell
                .begin_strip_gesture(output)
                .map(CompositorSwipe::Strip)
                .unwrap_or(CompositorSwipe::Unavailable),
            sweets_config::GestureAction::Discrete(_) => CompositorSwipe::Discrete { fired: false },
        };
        self.pointer_extensions.compositor_swipe = Some(execution);
    }

    fn update_owned_swipe(
        &mut self,
        binding: &sweets_config::GestureBinding,
        direction: sweets_config::GestureDirection,
        distance: f64,
        progress: f64,
        settings: sweets_config::GestureSettings,
    ) {
        let queued = match self.pointer_extensions.compositor_swipe.as_mut() {
            Some(CompositorSwipe::Workspace { generation, .. }) => {
                if self.shell.update_driven_workspace(*generation, progress) {
                    self.redraw_requested = true;
                }
                None
            }
            Some(CompositorSwipe::Strip(gesture)) => {
                let low = matches!(
                    direction,
                    sweets_config::GestureDirection::Left | sweets_config::GestureDirection::Up
                );
                let displacement = if low == settings.natural() {
                    distance
                } else {
                    -distance
                };
                if self.shell.update_strip_gesture(*gesture, displacement) {
                    self.sync_surface_output_membership();
                    self.redraw_requested = true;
                }
                None
            }
            Some(CompositorSwipe::Discrete { fired }) if !*fired => {
                if progress >= settings.cancel_ratio() {
                    if let sweets_config::GestureAction::Discrete(action) = binding.action()
                        && let Some(action) = action_from_binding(action)
                    {
                        *fired = true;
                        Some(action)
                    } else {
                        *fired = true;
                        None
                    }
                } else {
                    None
                }
            }
            Some(CompositorSwipe::Discrete { .. } | CompositorSwipe::Unavailable) | None => None,
        };
        if let Some(action) = queued {
            self.queue_action(DispatchedAction::denied(action));
        }
    }

    fn finish_owned_swipe(&mut self, end: GestureEnd) {
        let GestureEnd::Owned {
            binding,
            progress,
            velocity,
            settings,
            cancelled,
            ..
        } = end
        else {
            return;
        };
        let execution = self.pointer_extensions.compositor_swipe.take();
        self.pointer_extensions.compositor_swipe_output = None;
        match execution {
            Some(CompositorSwipe::Workspace { generation, target }) => {
                let commit = !cancelled
                    && (progress >= settings.cancel_ratio()
                        || velocity >= settings.min_speed_to_force());
                if self.shell.release_driven_workspace(generation, commit) == Some(target) {
                    self.switch_workspace(target);
                } else {
                    self.redraw_requested = true;
                }
            }
            Some(CompositorSwipe::Strip(gesture)) => {
                if cancelled && self.shell.cancel_strip_gesture(gesture) {
                    self.sync_surface_output_membership();
                    self.redraw_requested = true;
                }
            }
            Some(CompositorSwipe::Discrete { fired: false }) if !cancelled => {
                if progress >= settings.cancel_ratio()
                    && let sweets_config::GestureAction::Discrete(action) = binding.action()
                    && let Some(action) = action_from_binding(action)
                {
                    self.queue_action(DispatchedAction::denied(action));
                }
            }
            Some(CompositorSwipe::Discrete { fired: false }) => {}
            Some(CompositorSwipe::Discrete { fired: true } | CompositorSwipe::Unavailable)
            | None => {}
        }
    }

    pub(in crate::protocol) fn cancel_compositor_swipe(&mut self) {
        let end = self.input.cancel_swipe();
        if matches!(end, GestureEnd::Owned { .. }) {
            self.finish_owned_swipe(end);
        } else {
            self.pointer_extensions.compositor_swipe.take();
            self.pointer_extensions.compositor_swipe_output = None;
        }
    }

    fn pointer_output_name(&self) -> Option<String> {
        self.outputs
            .iter()
            .find(|output| {
                smithay::utils::Rectangle::new(output.output.current_location(), output.size)
                    .to_f64()
                    .contains(self.input.pointer_location)
            })
            .map(|output| output.output.name())
    }
}
