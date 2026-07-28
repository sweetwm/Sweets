use calloop::{Interest, Mode, PostAction, generic::Generic};
use tracing::warn;

use crate::capture::{CaptureMode, CaptureOutcome, MAX_PENDING_CAPTURES};

use super::{ResultContext, RuntimeError, RuntimeState};

impl RuntimeState {
    pub(super) fn process_pending_captures(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, RuntimeState>,
    ) -> Result<(), RuntimeError> {
        let output_names = self
            .backend
            .outputs()
            .into_iter()
            .map(|(output, _)| output.name())
            .collect::<Vec<_>>();
        self.capture.retain_outputs(&output_names);

        let requests = self.compositor.take_pending_captures();
        if requests.is_empty() {
            return Ok(());
        }
        let scene = self.compositor.scene_elements();
        let cursor = self.compositor.cursor_snapshot();
        for request in requests {
            if self.capture.in_flight() == MAX_PENDING_CAPTURES {
                self.compositor.requeue_capture(request);
                continue;
            }

            let outcome = match request.mode {
                CaptureMode::Immediate => {
                    self.backend
                        .capture(&scene, &cursor, &request.target, &request.buffer, None)
                }
                CaptureMode::Damage(stream) => {
                    let tracker = self.capture.tracker(stream, &request.target);
                    self.backend.capture(
                        &scene,
                        &cursor,
                        &request.target,
                        &request.buffer,
                        Some(tracker),
                    )
                }
            };
            match outcome {
                Ok(Some(CaptureOutcome::NoDamage)) => {
                    self.compositor.requeue_capture(request);
                }
                Ok(Some(CaptureOutcome::Captured { sync })) => {
                    self.complete_capture_after_sync(request, sync, loop_handle)?;
                }
                Ok(None) => request.fail(true),
                Err(error) => {
                    warn!(
                        output = request.target.output_name,
                        %error,
                        "screen capture rendering failed"
                    );
                    request.fail(false);
                }
            }
        }
        Ok(())
    }

    fn complete_capture_after_sync(
        &mut self,
        request: crate::protocol::CaptureRequest,
        sync: Option<smithay::backend::renderer::sync::SyncPoint>,
        loop_handle: &calloop::LoopHandle<'static, RuntimeState>,
    ) -> Result<(), RuntimeError> {
        let Some(sync_fd) = sync.and_then(|sync| sync.export()) else {
            request.success(true);
            return Ok(());
        };

        let generation = self.capture.generation();
        let output_name = request.target.output_name.clone();
        self.capture.begin_sync();
        let mut request = Some(request);
        loop_handle
            .insert_source(
                Generic::new(sync_fd, Interest::READ, Mode::OneShot),
                move |_, _, state| {
                    state.capture.finish_sync();
                    let Some(request) = request.take() else {
                        return Ok(PostAction::Remove);
                    };
                    if state.capture.generation() == generation
                        && state.compositor.capture_authorized()
                        && state.compositor.has_capture_output_name(&output_name)
                    {
                        request.success(true);
                    } else {
                        request.fail(true);
                    }
                    if let Err(error) = state.display.flush_clients() {
                        warn!(%error, "failed to flush completed screen capture");
                    }
                    Ok(PostAction::Remove)
                },
            )
            .map_err(calloop::Error::from)
            .context("registering a capture render fence")
            .map(|_| ())
    }
}
