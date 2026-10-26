use std::time::Instant;

use calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};
use tracing::warn;

use super::State;

impl State {
    pub(crate) fn update_input_activity(&mut self, handle: &LoopHandle<'static, State>) {
        if !self.ipc.has_activity_subscribers()
            && !self.ipc.activity.enabled()
            && self.ipc.activity_timer.is_none()
        {
            return;
        }
        let suspended = self
            .backend
            .native_mut()
            .is_some_and(|native| !native.rendering_active());
        if self.is_session_locked() || suspended || !self.ipc.has_activity_subscribers() {
            self.ipc.pause_input_activity();
        } else {
            self.ipc.resume_input_activity();
            let state = &mut **self;
            let native = state.backend.native_mut();
            state
                .ipc
                .activity
                .retain(|id| native.as_ref().is_some_and(|backend| backend.has_input(id)));
        }
        let now = Instant::now();
        self.ipc.publish_input_activity(now, handle);
        match self.ipc.activity.deadline(now) {
            None => {
                if let Some(token) = self.ipc.activity_timer.take() {
                    handle.remove(token);
                }
            }
            Some(deadline) if self.ipc.activity_timer.is_none() => {
                match handle.insert_source(Timer::from_deadline(deadline), |_, _, state| {
                    state.ipc.activity_timer = None;
                    TimeoutAction::Drop
                }) {
                    Ok(token) => self.ipc.activity_timer = Some(token),
                    Err(error) => {
                        warn!(%error, "failed to schedule input activity publication");
                        self.ipc.pause_input_activity();
                    }
                }
            }
            Some(_) => {}
        }
    }

    pub(crate) fn observe_native_input_activity(
        &mut self,
        event: &smithay::backend::input::InputEvent<
            smithay::backend::libinput::LibinputInputBackend,
        >,
    ) {
        if !self.ipc.activity.enabled()
            || self.is_session_locked()
            || !self.backend.rendering_active()
        {
            return;
        }
        let state = &mut **self;
        if let Some(id) = state
            .backend
            .native_mut()
            .and_then(|native| native.input_activity_id(event))
        {
            if matches!(
                event,
                smithay::backend::input::InputEvent::DeviceRemoved { .. }
            ) {
                state.ipc.activity.remove(id);
            } else {
                state.ipc.activity.observe(id);
            }
        }
    }
}
