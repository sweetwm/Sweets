mod grab;

use calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};
use smithay::{
    backend::input::InputTime,
    input::pointer::{Focus, GrabStartData},
    utils::{IsAlive, Rectangle, SERIAL_COUNTER},
};
use sweets_ipc::{ErrorCode, IpcError, PickedWindow, Response, ResponseData};
use tracing::debug;

use super::extensions::PointerSuspension;
use crate::{
    compositor::State,
    ipc::picker::{PendingPick, PickOutputs},
};

impl State {
    pub(crate) fn ipc_pick_active(&self) -> bool {
        self.runtime
            .as_ref()
            .is_some_and(|runtime| runtime.ipc.picker.is_some())
    }

    pub(crate) fn cancel_ipc_pick(&mut self) {
        self.set_ipc_pick_result(PickedWindow::Cancelled);
    }

    pub(crate) fn cancel_ipc_pick_grab(&mut self) {
        self.cancel_ipc_pick();
        let serial = self
            .runtime
            .as_ref()
            .and_then(|runtime| runtime.ipc.picker.as_ref())
            .map(|pick| pick.serial);
        if let Some(serial) = serial
            && self.pointer.has_grab(serial)
        {
            self.pointer()
                .unset_grab(self, SERIAL_COUNTER.next_serial(), InputTime::now());
            self.resume_pointer_interactions(PointerSuspension::Picker, InputTime::now());
        }
    }

    pub(crate) fn set_ipc_pick_result(&mut self, result: PickedWindow) {
        if let Some(pick) = self
            .runtime
            .as_mut()
            .and_then(|runtime| runtime.ipc.picker.as_mut())
        {
            pick.result.get_or_insert(result);
        }
    }

    pub(crate) fn begin_ipc_pick(
        &mut self,
        client: u64,
        request: u64,
        rendering_active: bool,
        handle: &LoopHandle<'static, State>,
    ) -> Result<(), IpcError> {
        if self.is_session_locked() {
            return Err(IpcError::new(ErrorCode::Locked, "session is locked"));
        }
        if self.ipc_pick_active()
            || self.pointer.is_grabbed()
            || self.keyboard.is_grabbed()
            || self.input.pointer_buttons_are_pressed()
            || self.overview_owns_input()
            || self.recent_windows_is_open()
            || self.input_method_keyboard_grab_active()
            || self.pointer_interactions_suspended()
            || self.pointer_gesture_owns_input()
            || self.shell.pointer_hit_needs_settle()
            || !rendering_active
            || !self.outputs.iter().any(|output| {
                output.size.w > 0
                    && output.size.h > 0
                    && self.output_is_powered(&output.output.name())
            })
        {
            return Err(IpcError::new(
                ErrorCode::Unavailable,
                "input is owned by another interaction",
            ));
        }
        let deadline = handle
            .insert_source(
                Timer::from_duration(std::time::Duration::from_secs(
                    sweets_ipc::PICK_WINDOW_TIMEOUT_SECS,
                )),
                move |_, _, state| {
                    if state
                        .ipc
                        .picker
                        .as_ref()
                        .is_some_and(|pick| pick.client == client)
                    {
                        state.set_ipc_pick_result(PickedWindow::TimedOut);
                    }
                    TimeoutAction::Drop
                },
            )
            .map_err(|error| {
                IpcError::new(
                    ErrorCode::Unavailable,
                    format!("could not arm selection deadline: {error}"),
                )
            })?;
        let serial = SERIAL_COUNTER.next_serial();
        let start = GrabStartData {
            focus: None,
            button: 0,
            location: self.input.pointer_location,
        };
        let time = InputTime::now();
        self.ipc.picker = Some(PendingPick {
            client,
            request,
            deadline,
            serial,
            outputs: self.pick_outputs(),
            result: None,
        });
        self.suspend_pointer_interactions(PointerSuspension::Picker, time);
        self.input.cancel_pending_shortcut_sequence();
        self.input.cancel_binding_hold();
        self.input
            .cancel_binding_repeat(crate::input::BindingRepeatCancel::OtherKeyPressed);
        self.input.cancel_tap_candidate();
        self.pointer()
            .set_grab(self, grab::PickGrab::new(start), serial, Focus::Clear);
        self.input.arm_click_reveal(None);
        self.input.pending_pointer_focus = None;
        self.update_pointer_focus(time);
        self.set_cursor_image(smithay::input::pointer::CursorImageStatus::Named(
            smithay::input::pointer::CursorIcon::Crosshair,
        ));
        self.request_redraw();
        debug!(client_id = client, "started interactive window selection");
        Ok(())
    }

    pub(crate) fn service_ipc_pick(
        &mut self,
        rendering_active: bool,
        handle: &LoopHandle<'static, State>,
    ) {
        let Some(pick) = self.ipc.picker.as_ref() else {
            return;
        };
        let context_lost = self.is_session_locked()
            || !rendering_active
            || self.keyboard.is_grabbed()
            || self.input_method_keyboard_grab_active()
            || self.overview_owns_input()
            || self.recent_windows_is_open()
            || self.shell.pointer_hit_needs_settle()
            || !self.pointer.has_grab(pick.serial)
            || pick.outputs != self.pick_outputs()
            || !self.ipc.has_client(pick.client);
        if context_lost && let Some(pick) = self.ipc.picker.as_mut() {
            pick.result = Some(PickedWindow::Cancelled);
        }
        let Some(result) = self.ipc.picker.as_ref().and_then(|pick| pick.result) else {
            return;
        };
        let Some(pick) = self.ipc.picker.take() else {
            return;
        };
        handle.remove(pick.deadline);
        let result = match result {
            PickedWindow::Selected(window)
                if self.is_session_locked()
                    || self
                        .ipc_view_snapshot(window.0)
                        .is_none_or(|snapshot| !snapshot.surface.alive()) =>
            {
                PickedWindow::Cancelled
            }
            _ => result,
        };
        let time = InputTime::now();
        if self.pointer.has_grab(pick.serial) {
            self.pointer()
                .unset_grab(self, SERIAL_COUNTER.next_serial(), time);
        }
        self.resume_pointer_interactions(PointerSuspension::Picker, time);
        if !self.pointer.is_grabbed() {
            self.set_cursor_image(smithay::input::pointer::CursorImageStatus::default_named());
        }
        self.repair_pointer();
        self.request_redraw();
        self.ipc.finish_interactive(
            pick.client,
            &Response::success(pick.request, ResponseData::PickedWindow(result)),
            handle,
        );
        debug!(
            client_id = pick.client,
            ?result,
            "finished interactive window selection"
        );
    }

    fn pick_outputs(&self) -> PickOutputs {
        self.outputs
            .iter()
            .map(|registered| {
                let output = &registered.output;
                (
                    output.name(),
                    Rectangle::new(output.current_location(), registered.size),
                    output.current_scale().fractional_scale(),
                    output.current_transform(),
                    self.output_is_powered(&output.name()),
                )
            })
            .collect()
    }
}
