use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use smithay::{
    output::Output,
    reexports::wayland_server::protocol::wl_pointer::WlPointer,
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

use sweets_ipc::{
    CaptureProtocol, CaptureSnapshot, CaptureTarget as ObservedTarget, OutputId, WindowId,
};

use super::{CaptureBuffer, CaptureMode, CaptureRequest, CaptureTarget, ModernOutput};
use crate::protocol::State;

#[derive(Debug)]
pub(in crate::protocol) struct ModernView(pub(in crate::protocol) crate::desktop::ViewId);

#[derive(Clone, Copy, Default)]
enum Demand {
    #[default]
    Empty,
    Primed,
    Requested(Instant),
}

/// how often a session has asked for a picture
#[derive(Default)]
pub(super) struct SessionDemand(Cell<Demand>);

impl SessionDemand {
    /// the first picture is a plain copy, so a screenshot never waits
    fn mode(&self, stream: u64) -> CaptureMode {
        match self.0.get() {
            Demand::Empty => CaptureMode::Immediate,
            Demand::Primed | Demand::Requested(_) => CaptureMode::Damage(stream),
        }
    }

    pub(super) fn request(&self, now: Instant) {
        self.0.set(match self.0.get() {
            Demand::Empty => Demand::Primed,
            Demand::Primed | Demand::Requested(_) => Demand::Requested(now),
        });
    }

    pub(super) fn requested(&self, now: Instant, interval: Duration) -> bool {
        // leave one interval for the shared timer and one for dispatch latency
        matches!(self.0.get(), Demand::Requested(at) if now.duration_since(at) < interval * 2)
    }
}

pub(in crate::protocol) fn source_output(source: &ImageCaptureSource) -> Option<Output> {
    source.user_data().get::<ModernOutput>()?.0.upgrade()
}

pub(in crate::protocol) fn source_view(
    source: &ImageCaptureSource,
) -> Option<crate::desktop::ViewId> {
    Some(source.user_data().get::<ModernView>()?.0)
}

fn target_for(state: &State, source: &ImageCaptureSource) -> Option<CaptureTarget> {
    if let Some(output) = source_output(source) {
        if !state
            .outputs
            .iter()
            .any(|registered| registered.output == output)
        {
            return None;
        }
        return CaptureTarget::full(&output, false).ok();
    }
    state.capture_target_for_view(source_view(source)?)
}

pub(in crate::protocol) fn constraints_for(
    state: &State,
    source: &ImageCaptureSource,
) -> Option<BufferConstraints> {
    let target = target_for(state, source)?;
    let dma = state.capture_dma(&target.output_name).and_then(|config| {
        let formats = match target.source {
            crate::capture::CaptureSource::Output { .. } => config.xrgb_formats(),
            crate::capture::CaptureSource::View(_) => config.argb_formats(),
        };
        (!formats.is_empty()).then_some(DmabufConstraints {
            node: config.node,
            formats,
        })
    });
    Some(BufferConstraints {
        size: Size::<i32, Buffer>::from((target.buffer_size.w, target.buffer_size.h)),
        shm: vec![target.shm_format()],
        dma,
    })
}

pub(in crate::protocol) fn constraints_match(
    current: &BufferConstraints,
    next: &BufferConstraints,
) -> bool {
    current.size == next.size
        && current.shm == next.shm
        && match (&current.dma, &next.dma) {
            (None, None) => true,
            (Some(current), Some(next)) => {
                current.node == next.node && current.formats == next.formats
            }
            _ => false,
        }
}

impl ImageCaptureSourceHandler for State {
    fn source_destroyed(&mut self, _source: ImageCaptureSource) {
        // the source resource is a creation-time descriptor.
    }
}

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
            tracing::debug!("capture session refused by authorization or admission limit");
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
        let source = session.source();
        let target = if let Some(view) = source_view(&source) {
            self.redraw_requested = true;
            ObservedTarget::Window(WindowId(view.number()))
        } else if let Some(output) = source_output(&source) {
            ObservedTarget::Output(OutputId(output.name()))
        } else {
            tracing::debug!("capture session stopped because its source is gone");
            return;
        };
        session
            .user_data()
            .insert_if_missing(SessionDemand::default);
        session.user_data().insert_if_missing(|| CaptureSnapshot {
            id: self.capture.next_stream(),
            target,
            protocol: CaptureProtocol::ExtImageCopyCapture,
            continuing: None,
            pid: session
                .client()
                .as_ref()
                .and_then(crate::protocol::client::client_pid),
        });
        self.capture.modern_sessions.push(session);
    }

    fn frame(&mut self, session: &SessionRef, frame: Frame) {
        let data = session.user_data();
        let (Some(mut target), Some(capture), Some(demand)) = (
            target_for(self, &session.source()),
            data.get::<CaptureSnapshot>(),
            data.get::<SessionDemand>(),
        ) else {
            frame.fail(CaptureFailureReason::Stopped);
            return;
        };
        target.include_cursor = session.draw_cursor();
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
        let request = CaptureRequest::modern(target, buffer, frame, demand.mode(capture.id));
        if let Some(request) = self.queue_capture(request) {
            request.fail(false);
        } else {
            demand.request(Instant::now());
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
    }

    fn session_destroyed(&mut self, session: SessionRef) {
        self.redraw_requested |= source_view(&session.source()).is_some();
        self.capture
            .modern_sessions
            .retain(|owned| owned != &session);
        self.capture.image_copy.cleanup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_repeated_admitted_requests_keep_capture_pacing_live() {
        let demand = SessionDemand::default();
        let now = Instant::now();
        let interval = Duration::from_millis(100);
        assert_eq!(demand.mode(7), CaptureMode::Immediate);
        demand.request(now);
        assert_eq!(demand.mode(7), CaptureMode::Damage(7));
        assert!(!demand.requested(now, interval));

        demand.request(now + interval);
        assert!(demand.requested(now + interval * 2, interval));
        assert!(!demand.requested(now + interval * 3, interval));
        demand.request(now + interval * 3);
        assert!(demand.requested(now + interval * 3, interval));
    }
}
