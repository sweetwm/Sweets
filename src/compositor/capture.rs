use std::time::Duration;

use calloop::{
    Interest, Mode, PostAction,
    generic::Generic,
    timer::{TimeoutAction, Timer},
};
use tracing::warn;

use crate::capture::{CaptureMode, CaptureOutcome, MAX_PENDING_CAPTURES};

use super::{ResultContext, RuntimeError, State};

impl State {
    pub(super) fn process_pending_captures(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        let output_names = self
            .backend
            .outputs()
            .into_iter()
            .map(|(output, _)| output.name())
            .collect::<Vec<_>>();
        let active_streams = self.active_capture_damage_streams();
        self.capture_engine.retain_outputs(&output_names);
        self.capture_engine.retain_streams(&active_streams);

        let requests = self.take_pending_captures();
        if requests.is_empty() {
            return Ok(());
        }
        let cursor = self.cursor_snapshot();
        for request in requests {
            if self.capture_engine.in_flight() == MAX_PENDING_CAPTURES {
                self.requeue_capture(request);
                continue;
            }
            let Some(scene) = self.capture_scene_for_target(&request.target) else {
                request.fail(true);
                continue;
            };
            let mut capture_cursor = cursor.clone();
            capture_cursor.location += scene.cursor_offset;
            if let Some(icon) = capture_cursor.dnd_icon.as_mut() {
                icon.location += scene.cursor_offset;
            }

            let outcome = match request.mode {
                CaptureMode::Immediate => self.backend.capture(
                    &scene.elements,
                    &capture_cursor,
                    &request.target,
                    &request.buffer,
                    None,
                ),
                CaptureMode::Damage(stream) => {
                    let runtime = &mut **self;
                    let tracker = runtime.capture_engine.tracker(stream, &request.target);
                    runtime.backend.capture(
                        &scene.elements,
                        &capture_cursor,
                        &request.target,
                        &request.buffer,
                        Some(tracker),
                    )
                }
            };
            match outcome {
                Ok(Some(CaptureOutcome::NoDamage)) => {
                    self.requeue_capture(request);
                }
                Ok(Some(CaptureOutcome::Captured { sync, readback })) => {
                    self.complete_capture_after_sync(request, sync, readback, loop_handle)?;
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
        readback: Option<smithay::backend::renderer::gles::GlesMapping>,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        let Some(sync) = sync else {
            self.finish_capture_request(request, readback);
            return Ok(());
        };
        if sync.is_reached() {
            self.finish_capture_request(request, readback);
            return Ok(());
        }

        let generation = self.capture_engine.generation();
        self.capture_engine.begin_sync();
        let mut request = Some(request);
        let mut readback = readback;
        let Some(sync_fd) = sync.export() else {
            loop_handle
                .insert_source(
                    Timer::from_duration(Duration::from_millis(1)),
                    move |_, _, state| {
                        if !sync.is_reached() {
                            return TimeoutAction::ToDuration(Duration::from_millis(1));
                        }
                        let Some(request) = request.take() else {
                            return TimeoutAction::Drop;
                        };
                        state.finish_fenced_capture(request, readback.take(), generation);
                        TimeoutAction::Drop
                    },
                )
                .map_err(calloop::Error::from)
                .context("registering a capture render-fence poll")?;
            return Ok(());
        };
        loop_handle
            .insert_source(
                Generic::new(sync_fd, Interest::READ, Mode::OneShot),
                move |_, _, state| {
                    let Some(request) = request.take() else {
                        return Ok(PostAction::Remove);
                    };
                    state.finish_fenced_capture(request, readback.take(), generation);
                    Ok(PostAction::Remove)
                },
            )
            .map_err(calloop::Error::from)
            .context("registering a capture render fence")
            .map(|_| ())
    }

    fn finish_fenced_capture(
        &mut self,
        request: crate::protocol::CaptureRequest,
        readback: Option<smithay::backend::renderer::gles::GlesMapping>,
        generation: u64,
    ) {
        self.capture_engine.finish_sync();
        if self.capture_engine.generation() == generation
            && self.capture_authorized()
            && self.capture_target_available(&request.target)
        {
            self.finish_capture_request(request, readback);
        } else {
            request.fail(true);
        }
        if let Err(error) = self.display_handle.clone().flush_clients() {
            warn!(%error, "failed to flush completed screen capture");
        }
    }

    fn finish_capture_request(
        &mut self,
        request: crate::protocol::CaptureRequest,
        readback: Option<smithay::backend::renderer::gles::GlesMapping>,
    ) {
        let Some(readback) = readback else {
            request.success(true);
            return;
        };
        match self
            .backend
            .finish_capture_readback(&request.target, &request.buffer, &readback)
        {
            Ok(true) => request.success(true),
            Ok(false) => request.fail(true),
            Err(error) => {
                warn!(
                    output = request.target.output_name,
                    %error,
                    "screen capture readback failed"
                );
                request.fail(false);
            }
        }
    }
}
