use super::State;
use calloop::timer::{TimeoutAction, Timer};

impl State {
    pub(crate) fn scratchpad_backend_active(&self) -> bool {
        self.backend.rendering_active()
    }

    pub(super) fn update_scratchpad_timer(&mut self, handle: &calloop::LoopHandle<'static, State>) {
        let deadline = self.next_scratchpad_deadline();
        if self
            .scratchpad_timer
            .as_ref()
            .is_some_and(|(_, current)| Some(*current) == deadline)
        {
            return;
        }
        if let Some((token, _)) = self.scratchpad_timer.take() {
            handle.remove(token);
        }
        let Some(deadline) = deadline else {
            return;
        };
        match handle.insert_source(Timer::from_deadline(deadline), |now, _, state| {
            state.scratchpad_timer = None;
            state.expire_scratchpad_launches(now);
            TimeoutAction::Drop
        }) {
            Ok(token) => self.scratchpad_timer = Some((token, deadline)),
            Err(error) => {
                tracing::warn!(%error, "could not register scratchpad startup deadline");
                // retire the reservation rather than retain a launch forever
                // when this event loop cannot wake for its expiry
                self.expire_scratchpad_launches(deadline);
            }
        }
    }
}
