use calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};

use super::{ResultContext, RuntimeError, State};

impl State {
    pub(super) fn update_dnd_overview_timer(
        &mut self,
        handle: &LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        self.refresh_dnd_overview();
        let deadline = self.dnd_overview_deadline();
        if self.dnd_overview_timer.as_ref().map(|(_, key)| *key)
            == deadline.map(|(serial, generation, _)| (serial, generation))
        {
            return Ok(());
        }
        if let Some((token, _)) = self.dnd_overview_timer.take() {
            handle.remove(token);
        }
        if let Some((serial, generation, deadline)) = deadline {
            let token = handle
                .insert_source(Timer::from_deadline(deadline), move |_, _, state| {
                    state.dnd_overview_timer = None;
                    state.handle_dnd_overview_timeout(serial, generation);
                    TimeoutAction::Drop
                })
                .map_err(calloop::Error::from)
                .context("registering data drag Overview dwell")?;
            self.dnd_overview_timer = Some((token, (serial, generation)));
        }
        Ok(())
    }
}
