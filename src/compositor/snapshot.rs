use std::time::Duration;

use calloop::{
    Interest, Mode, PostAction, RegistrationToken,
    generic::Generic,
    timer::{TimeoutAction, Timer},
};

use crate::rendering::RetainedCopyFence;

use super::{ResultContext, RuntimeError, State};

const POLL_INTERVAL: Duration = Duration::from_millis(1);
const COPY_TIMEOUT: Duration = Duration::from_secs(2);

/// a copy lease and the event sources that complete or time it out
pub(super) struct SnapshotFenceJob {
    fence: RetainedCopyFence,
    completion: RegistrationToken,
    deadline: RegistrationToken,
}

impl State {
    /// registers GPU completions independently of display redraws
    pub(super) fn watch_snapshot_fences(
        &mut self,
        handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        self.snapshot_fences.retain(|job| {
            if !job.fence.poll_ready() {
                return true;
            }
            handle.remove(job.completion);
            handle.remove(job.deadline);
            false
        });
        for fence in self.backend.take_retained_copy_fences() {
            self.watch_snapshot_fence(handle, fence)?;
        }
        Ok(())
    }

    fn watch_snapshot_fence(
        &mut self,
        handle: &calloop::LoopHandle<'static, State>,
        fence: RetainedCopyFence,
    ) -> Result<(), RuntimeError> {
        let completion_fence = fence.clone();
        let completion = match fence.export() {
            Some(fd) => handle
                .insert_source(
                    Generic::new(fd, Interest::READ, Mode::Level),
                    move |_, _, _| {
                        Ok(if completion_fence.poll_ready() {
                            PostAction::Remove
                        } else {
                            PostAction::Continue
                        })
                    },
                )
                .map_err(calloop::Error::from)
                .context("registering a retained-image copy fence")?,
            None => handle
                .insert_source(Timer::from_duration(POLL_INTERVAL), move |_, _, _| {
                    if completion_fence.poll_ready() {
                        TimeoutAction::Drop
                    } else {
                        TimeoutAction::ToDuration(POLL_INTERVAL)
                    }
                })
                .map_err(calloop::Error::from)
                .context("registering a retained-image copy fence poll")?,
        };
        let deadline_fence = fence.clone();
        let deadline = handle
                .insert_source(Timer::from_duration(COPY_TIMEOUT), move |_, _, state| {
                    if !deadline_fence.poll_ready() {
                        tracing::error!("retained-image copy fence timed out; preserving client buffers during shutdown");
                        state.fatal_error = Some(RuntimeError::message(
                            "retained-image copy fence did not signal before its safety deadline",
                        ));
                    }
                    TimeoutAction::Drop
                })
                .map_err(calloop::Error::from)
                .context("registering a retained-image copy fence deadline")?;
        self.snapshot_fences.push(SnapshotFenceJob {
            fence,
            completion,
            deadline,
        });
        Ok(())
    }
}
