use calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};

use super::{RuntimeError, State};
use crate::protocol::RenderTimerUpdate;

impl State {
    pub(super) fn update_render_timers(&mut self, loop_handle: &LoopHandle<'static, State>) {
        let names = self.frame_output_names();
        let retired = self
            .render_timers
            .keys()
            .filter(|name| !names.contains(name))
            .cloned()
            .collect::<Vec<_>>();
        for name in retired {
            if let Some(token) = self.render_timers.remove(&name) {
                loop_handle.remove(token);
            }
        }
        for update in self.take_render_timer_updates() {
            let name = match &update {
                RenderTimerUpdate::Schedule { output_name, .. }
                | RenderTimerUpdate::Cancel { output_name } => output_name,
            };
            if let Some(token) = self.render_timers.remove(name) {
                loop_handle.remove(token);
            }
            let RenderTimerUpdate::Schedule {
                output_name,
                output,
                generation,
                deadline,
            } = update
            else {
                continue;
            };
            let callback_name = output_name.clone();
            let callback_output = output.clone();
            let callback_loop = loop_handle.clone();
            match loop_handle.insert_source(Timer::from_deadline(deadline), move |_, _, state| {
                state.render_timers.remove(&callback_name);
                if let Some(output) = state.handle_render_timer(&callback_output, generation, false)
                    && let Err(error) = state.render_deadline_output(&output, &callback_loop)
                {
                    tracing::error!(%error, "native render at deadline failed");
                    state.fatal_error = Some(error);
                }
                TimeoutAction::Drop
            }) {
                Ok(token) => {
                    self.render_timers.insert(output_name, token);
                }
                Err(error) => {
                    tracing::warn!(output = output_name, %error, "could not register native render deadline; rendering immediately");
                    if let Some(output) = self.handle_render_timer(&output, generation, true)
                        && let Err(error) = self.render_deadline_output(&output, loop_handle)
                    {
                        self.fatal_error = Some(error);
                    }
                }
            }
        }
    }

    fn render_deadline_output(
        &mut self,
        output: &smithay::output::Output,
        loop_handle: &LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        if self.presentation_swap_is_incomplete() {
            self.request_redraw();
        } else {
            self.render_native_outputs_with_queue_recovery(Some(output), loop_handle)?;
        }
        Ok(())
    }
}
