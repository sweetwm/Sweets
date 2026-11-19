use std::time::Instant;

use calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};

use super::{ResultContext, RuntimeError, State};

impl State {
    pub(super) fn update_hot_corner_timer(
        &mut self,
        handle: &LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        self.refresh_hot_corner_dwell();
        if self
            .hot_corner_deadline()
            .is_some_and(|deadline| deadline <= Instant::now())
        {
            if !self.pending_actions.is_empty() {
                self.process_pending_actions();
            }
            if !self.shutdown_requested && self.finish_hot_corner_dwell(Instant::now()) {
                self.process_pending_actions();
            }
        }

        let deadline = self.hot_corner_deadline();
        if self.hot_corner_timer.map(|(_, deadline)| deadline) == deadline {
            return Ok(());
        }
        if let Some((token, _)) = self.hot_corner_timer.take() {
            handle.remove(token);
        }
        if let Some(deadline) = deadline {
            // A wakeup cannot outrun input, lock requests or a reload in the same turn.
            let token = handle
                .insert_source(Timer::from_deadline(deadline), |_, _, state| {
                    state.hot_corner_timer = None;
                    TimeoutAction::Drop
                })
                .map_err(calloop::Error::from)
                .context("registering hot corner dwell")?;
            self.hot_corner_timer = Some((token, deadline));
        }
        Ok(())
    }
}
