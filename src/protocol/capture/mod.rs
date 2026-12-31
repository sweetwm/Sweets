use std::{
    collections::{HashMap, VecDeque},
    time::Duration,
};

use smithay::{
    output::WeakOutput,
    utils::{Buffer, Clock, Monotonic, Rectangle},
    wayland::{
        image_capture_source::{ImageCaptureSourceState, OutputCaptureSourceState},
        image_copy_capture::{CaptureFailureReason, Frame, ImageCopyCaptureState, Session},
    },
};

use super::State;
use crate::capture::{
    CaptureBuffer, CaptureDmaConfig, CaptureMode, CaptureTarget, MAX_PENDING_CAPTURES,
    capture_queue_fits,
};
use sweets_ipc::{CaptureSnapshot, CaptureTarget as ObservedTarget};

mod completion;
mod modern;
mod state;
mod toplevel;
mod wlr;

const MAX_CAPTURE_SESSIONS: usize = 8;

#[derive(Default)]
struct WlrStream {
    references: usize,
    capture: Option<CaptureSnapshot>,
}

#[derive(Default)]
struct WlrStreamReferences(HashMap<u64, WlrStream>);

impl WlrStreamReferences {
    fn retain(&mut self, stream: u64) {
        self.0.entry(stream).or_default().references += 1;
    }

    fn release(&mut self, stream: u64) {
        let Some(entry) = self.0.get_mut(&stream) else {
            return;
        };
        entry.references = entry.references.saturating_sub(1);
        if entry.references == 0 {
            self.0.remove(&stream);
        }
    }

    fn active(&self) -> Vec<u64> {
        self.0.keys().copied().collect()
    }
}

pub(crate) struct CaptureScene {
    pub(crate) elements: Vec<crate::shell::SceneElement>,
    pub(crate) cursor_offset: Option<smithay::utils::Point<f64, smithay::utils::Logical>>,
    pub(crate) may_reuse_display: bool,
}

pub(in crate::protocol) struct CaptureProtocolState {
    pub(in crate::protocol) _image_source: ImageCaptureSourceState,
    pub(in crate::protocol) output_source: OutputCaptureSourceState,
    pub(in crate::protocol) image_copy: ImageCopyCaptureState,
    pub(in crate::protocol) modern_sessions: Vec<Session>,
    pending: VecDeque<CaptureRequest>,
    dma: HashMap<String, CaptureDmaConfig>,
    authorization: CaptureAuthorization,
    pub(in crate::protocol) wlr_frame_count: usize,
    pub(in crate::protocol) wlr_manager_count: usize,
    wlr_stream_references: WlrStreamReferences,
    pub(in crate::protocol) generation: u64,
    next_stream: u64,
}

impl CaptureProtocolState {
    pub(in crate::protocol) fn new(
        display: &smithay::reexports::wayland_server::DisplayHandle,
    ) -> Self {
        wlr::create_global(display);
        toplevel::create_global(display);
        Self {
            _image_source: ImageCaptureSourceState::new(),
            output_source: OutputCaptureSourceState::new_with_filter::<State, _>(
                display,
                |client: &smithay::reexports::wayland_server::Client| {
                    super::security::client_may_use(
                        client,
                        sweets_config::PermissionProtocol::Screencopy,
                    )
                },
            ),
            image_copy: ImageCopyCaptureState::new_with_filter::<State, _>(
                display,
                |client: &smithay::reexports::wayland_server::Client| {
                    super::security::client_may_use(
                        client,
                        sweets_config::PermissionProtocol::Screencopy,
                    )
                },
            ),
            modern_sessions: Vec::new(),
            pending: VecDeque::new(),
            dma: HashMap::new(),
            authorization: CaptureAuthorization::default(),
            wlr_frame_count: 0,
            wlr_manager_count: 0,
            wlr_stream_references: WlrStreamReferences::default(),
            generation: 0,
            next_stream: 1,
        }
    }

    pub(in crate::protocol) fn next_stream(&mut self) -> u64 {
        let stream = self.next_stream;
        self.next_stream = self.next_stream.wrapping_add(1).max(1);
        stream
    }

    fn retain_wlr_stream(&mut self, stream: u64) {
        self.wlr_stream_references.retain(stream);
    }

    fn release_wlr_stream(&mut self, stream: u64) {
        self.wlr_stream_references.release(stream);
    }

    fn active_streams(&self) -> Vec<u64> {
        let mut streams = self.wlr_stream_references.active();
        streams.extend(
            self.modern_sessions
                .iter()
                .filter_map(|session| session.user_data().get::<CaptureSnapshot>())
                .map(|capture| capture.id),
        );
        streams
    }

    fn queue(&mut self, request: CaptureRequest) -> Option<CaptureRequest> {
        // a stream can wait for hours, so it must not use up the screenshots' share
        let fits = match request.mode {
            CaptureMode::Damage(_) => {
                let mut waiting = self
                    .pending
                    .iter()
                    .filter(|pending| pending.mode != CaptureMode::Immediate);
                waiting.clone().count() < MAX_PENDING_CAPTURES
                    && waiting.all(|pending| pending.mode != request.mode)
            }
            CaptureMode::Immediate => {
                let copies = self
                    .pending
                    .iter()
                    .filter(|pending| pending.mode == CaptureMode::Immediate);
                capture_queue_fits(
                    copies.clone().count(),
                    copies.map(|pending| pending.target.byte_len()).sum(),
                    request.target.byte_len(),
                )
            }
        };
        if !self.authorized() || !fits {
            return Some(request);
        }
        self.pending.push_back(request);
        None
    }

    fn take_pending(&mut self) -> Vec<CaptureRequest> {
        self.pending.drain(..).collect()
    }

    fn retain_outputs(&mut self, output_names: &[String]) {
        self.pending.retain(|request| {
            output_names
                .iter()
                .any(|name| name == &request.target.output_name)
        });
        self.modern_sessions.retain(|session| {
            let source = session.source();
            modern::source_output(&source)
                .is_some_and(|output| output_names.contains(&output.name()))
                || modern::source_view(&source).is_some()
        });
        for stream in self.wlr_stream_references.0.values_mut() {
            if stream.capture.as_ref().is_some_and(|capture| {
                matches!(&capture.target, ObservedTarget::Output(id) if !output_names.contains(&id.0))
            }) {
                stream.capture = None;
            }
        }
        self.dma.retain(|name, _| output_names.contains(name));
        self.image_copy.cleanup();
    }

    fn cancel(&mut self) {
        self.pending.clear();
        self.modern_sessions.clear();
        for stream in self.wlr_stream_references.0.values_mut() {
            stream.capture = None;
        }
        self.image_copy.cleanup();
    }

    fn authorized(&self) -> bool {
        self.authorization.allowed()
    }

    fn remove_wlr_frame(
        &mut self,
        frame: &smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
    ) {
        self.pending.retain(|request| !request.is_wlr_frame(frame));
    }
}

#[derive(Debug)]
struct CaptureAuthorization {
    session_active: bool,
    lock_active: bool,
    renderer_healthy: bool,
}

impl Default for CaptureAuthorization {
    fn default() -> Self {
        Self {
            session_active: true,
            lock_active: false,
            renderer_healthy: true,
        }
    }
}

impl CaptureAuthorization {
    fn allowed(&self) -> bool {
        self.session_active && !self.lock_active && self.renderer_healthy
    }
}

pub(crate) struct CaptureRequest {
    pub(crate) target: CaptureTarget,
    pub(crate) buffer: CaptureBuffer,
    pub(crate) mode: CaptureMode,
    pub(crate) kind: sweets_config::CaptureKind,
    completion: Option<CaptureCompletion>,
}

impl CaptureRequest {
    fn modern(
        target: CaptureTarget,
        buffer: CaptureBuffer,
        frame: Frame,
        mode: CaptureMode,
    ) -> Self {
        Self {
            target,
            buffer,
            mode,
            kind: sweets_config::CaptureKind::Stream,
            completion: Some(CaptureCompletion::Modern(frame)),
        }
    }

    fn wlr(
        target: CaptureTarget,
        buffer: CaptureBuffer,
        completion: wlr::WlrCompletion,
        mode: CaptureMode,
    ) -> Self {
        Self {
            target,
            buffer,
            // `copy_with_damage` is how a recorder and the portal ask for a
            // stream; a plain `copy` is one screenshot
            kind: match mode {
                CaptureMode::Damage(_) => sweets_config::CaptureKind::Stream,
                CaptureMode::Immediate => sweets_config::CaptureKind::OneShot,
            },
            mode,
            completion: Some(CaptureCompletion::Wlr(completion)),
        }
    }

    pub(crate) fn success(mut self, full_damage: bool) {
        let Some(completion) = self.completion.take() else {
            return;
        };
        let damage = full_damage.then(|| {
            vec![Rectangle::<i32, Buffer>::from_size(
                (self.target.buffer_size.w, self.target.buffer_size.h).into(),
            )]
        });
        let presented = Duration::from(Clock::<Monotonic>::new().now());
        match completion {
            CaptureCompletion::Modern(frame) => {
                frame.success(self.target.transform, damage, presented);
            }
            CaptureCompletion::Wlr(completion) => completion.success(damage, presented),
        }
    }

    /// Smithay reports a stopped session itself, so a client may retry after this
    pub(crate) fn fail(mut self, target_changed: bool) {
        let Some(completion) = self.completion.take() else {
            return;
        };
        match completion {
            CaptureCompletion::Modern(frame) => frame.fail(if target_changed {
                CaptureFailureReason::BufferConstraints
            } else {
                CaptureFailureReason::Unknown
            }),
            CaptureCompletion::Wlr(completion) => completion.fail(),
        }
    }

    fn is_wlr_frame(
        &self,
        frame: &smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
    ) -> bool {
        matches!(
            self.completion.as_ref(),
            Some(CaptureCompletion::Wlr(completion)) if completion.frame() == frame
        )
    }
}

enum CaptureCompletion {
    Modern(Frame),
    Wlr(wlr::WlrCompletion),
}

#[derive(Debug)]
struct ModernOutput(WeakOutput);

#[cfg(test)]
mod tests {
    use super::WlrStreamReferences;

    #[test]
    fn wlr_damage_stream_lives_until_manager_and_frames_are_gone() {
        let mut references = WlrStreamReferences::default();
        references.retain(7);
        references.retain(7);
        references.retain(9);
        assert_eq!(references.active().len(), 2);

        references.release(7);
        assert!(references.active().contains(&7));
        references.release(7);
        assert!(!references.active().contains(&7));

        references.release(9);
        references.release(9);
        assert!(references.active().is_empty());
    }
}
