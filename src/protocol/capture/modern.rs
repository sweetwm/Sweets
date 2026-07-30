use smithay::{
    delegate_image_capture_source, delegate_image_copy_capture, delegate_output_capture_source,
    output::Output,
    reexports::wayland_server::protocol::{wl_pointer::WlPointer, wl_shm},
    utils::{Buffer, Size},
    wayland::{
        image_capture_source::{
            ImageCaptureSource, ImageCaptureSourceHandler, OutputCaptureSourceHandler,
            OutputCaptureSourceState,
        },
        image_copy_capture::{
            BufferConstraints, CaptureFailureReason, CursorSessionRef, DmabufConstraints, Frame,
            FrameRef, ImageCopyCaptureHandler, ImageCopyCaptureState, Session, SessionRef,
        },
    },
};

use super::{CaptureBuffer, CaptureRequest, CaptureTarget, ModernOutput};
use crate::protocol::State;

pub(in crate::protocol) fn source_output(source: &ImageCaptureSource) -> Option<Output> {
    source.user_data().get::<ModernOutput>()?.0.upgrade()
}

pub(in crate::protocol) fn constraints_for(
    state: &State,
    source: &ImageCaptureSource,
) -> Option<BufferConstraints> {
    let output = source_output(source)?;
    if !state
        .outputs
        .iter()
        .any(|registered| registered.output == output)
    {
        return None;
    }
    let target = CaptureTarget::full(&output, false).ok()?;
    let dma = state.capture_dma(&target.output_name).and_then(|config| {
        let formats = config.xrgb_formats();
        (!formats.is_empty()).then_some(DmabufConstraints {
            node: config.node,
            formats,
        })
    });
    Some(BufferConstraints {
        size: Size::<i32, Buffer>::from((target.buffer_size.w, target.buffer_size.h)),
        shm: vec![wl_shm::Format::Xrgb8888],
        dma,
    })
}

impl ImageCaptureSourceHandler for State {}

impl OutputCaptureSourceHandler for State {
    fn output_capture_source_state(&mut self) -> &mut OutputCaptureSourceState {
        &mut self.capture.output_source
    }

    fn output_source_created(&mut self, source: ImageCaptureSource, output: &Output) {
        source
            .user_data()
            .insert_if_missing(|| ModernOutput(output.downgrade()));
    }
}

impl ImageCopyCaptureHandler for State {
    fn image_copy_capture_state(&mut self) -> &mut ImageCopyCaptureState {
        &mut self.capture.image_copy
    }

    fn capture_constraints(&mut self, source: &ImageCaptureSource) -> Option<BufferConstraints> {
        if !self.capture_session_available() {
            return None;
        }
        constraints_for(self, source)
    }

    fn cursor_capture_constraints(
        &mut self,
        _source: &ImageCaptureSource,
        _pointer: &WlPointer,
    ) -> Option<BufferConstraints> {
        None
    }

    fn new_session(&mut self, session: Session) {
        self.capture.modern_sessions.push(session);
        self.redraw_requested = true;
    }

    fn frame(&mut self, session: &SessionRef, frame: Frame) {
        let Some(output) = source_output(&session.source()) else {
            frame.fail(CaptureFailureReason::Stopped);
            return;
        };
        if !self
            .outputs
            .iter()
            .any(|registered| registered.output == output)
        {
            frame.fail(CaptureFailureReason::Stopped);
            return;
        }
        let Ok(target) = CaptureTarget::full(&output, session.draw_cursor()) else {
            frame.fail(CaptureFailureReason::Unknown);
            return;
        };
        let resource = frame.buffer();
        let buffer = match CaptureBuffer::from_resource(
            resource,
            &target,
            self.capture_dma(&target.output_name),
        ) {
            Ok(buffer) => buffer,
            Err(_) => {
                frame.fail(CaptureFailureReason::BufferConstraints);
                return;
            }
        };
        let request = CaptureRequest::modern(target, buffer, frame);
        if let Some(request) = self.queue_capture(request) {
            request.fail(false);
        }
    }

    fn cursor_frame(&mut self, _session: &CursorSessionRef, frame: Frame) {
        frame.fail(CaptureFailureReason::Unknown);
    }

    fn frame_aborted(&mut self, frame: FrameRef) {
        self.capture.pending.retain(|request| {
            !matches!(
                request.completion.as_ref(),
                Some(super::CaptureCompletion::Modern(pending)) if pending == &frame
            )
        });
        self.capture.pending_bytes = self
            .capture
            .pending
            .iter()
            .map(|request| request.target.byte_len())
            .sum();
    }

    fn session_destroyed(&mut self, session: SessionRef) {
        self.capture
            .modern_sessions
            .retain(|owned| owned != &session);
        self.capture.image_copy.cleanup();
        self.redraw_requested = true;
    }
}

delegate_image_capture_source!(State);
delegate_output_capture_source!(State);
delegate_image_copy_capture!(State);
