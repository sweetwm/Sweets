use std::{
    collections::{HashMap, VecDeque},
    time::Duration,
};

use smithay::{
    output::{Output, WeakOutput},
    reexports::wayland_server::protocol::wl_output::WlOutput,
    utils::{Buffer, Clock, Monotonic, Rectangle},
    wayland::{
        image_capture_source::{ImageCaptureSourceState, OutputCaptureSourceState},
        image_copy_capture::{CaptureFailureReason, Frame, ImageCopyCaptureState, Session},
    },
};

use super::State;
use crate::capture::{
    CaptureBuffer, CaptureDmaConfig, CaptureMode, CaptureTarget, capture_queue_fits,
};

mod completion;
mod modern;
mod wlr;

const MAX_CAPTURE_SESSIONS: usize = 8;

pub(in crate::protocol) struct CaptureProtocolState {
    pub(in crate::protocol) _image_source: ImageCaptureSourceState,
    pub(in crate::protocol) output_source: OutputCaptureSourceState,
    pub(in crate::protocol) image_copy: ImageCopyCaptureState,
    pub(in crate::protocol) modern_sessions: Vec<Session>,
    pending: VecDeque<CaptureRequest>,
    pending_bytes: u64,
    dma: HashMap<String, CaptureDmaConfig>,
    authorization: CaptureAuthorization,
    pub(in crate::protocol) wlr_frame_count: usize,
    pub(in crate::protocol) wlr_manager_count: usize,
    pub(in crate::protocol) generation: u64,
    next_stream: u64,
}

impl CaptureProtocolState {
    pub(in crate::protocol) fn new(
        display: &smithay::reexports::wayland_server::DisplayHandle,
    ) -> Self {
        wlr::create_global(display);
        Self {
            _image_source: ImageCaptureSourceState::new(),
            output_source: OutputCaptureSourceState::new_with_filter::<State, _>(
                display,
                super::security::client_is_unrestricted,
            ),
            image_copy: ImageCopyCaptureState::new_with_filter::<State, _>(
                display,
                super::security::client_is_unrestricted,
            ),
            modern_sessions: Vec::new(),
            pending: VecDeque::new(),
            pending_bytes: 0,
            dma: HashMap::new(),
            authorization: CaptureAuthorization::default(),
            wlr_frame_count: 0,
            wlr_manager_count: 0,
            generation: 0,
            next_stream: 1,
        }
    }

    pub(in crate::protocol) fn next_stream(&mut self) -> u64 {
        let stream = self.next_stream;
        self.next_stream = self.next_stream.wrapping_add(1).max(1);
        stream
    }

    fn queue(&mut self, request: CaptureRequest) -> Option<CaptureRequest> {
        let bytes = request.target.byte_len();
        let duplicate_damage = matches!(request.mode, CaptureMode::Damage(stream) if self
            .pending
            .iter()
            .any(|pending| pending.mode == CaptureMode::Damage(stream)));
        if !self.authorized()
            || duplicate_damage
            || !capture_queue_fits(self.pending.len(), self.pending_bytes, bytes)
        {
            return Some(request);
        }
        self.pending_bytes += bytes;
        self.pending.push_back(request);
        None
    }

    fn take_pending(&mut self) -> Vec<CaptureRequest> {
        self.pending_bytes = 0;
        self.pending.drain(..).collect()
    }

    fn retain_outputs(&mut self, output_names: &[String]) {
        self.pending.retain(|request| {
            output_names
                .iter()
                .any(|name| name == &request.target.output_name)
        });
        self.pending_bytes = self
            .pending
            .iter()
            .map(|request| request.target.byte_len())
            .sum();
        self.modern_sessions.retain(|session| {
            modern::source_output(&session.source())
                .is_some_and(|output| output_names.contains(&output.name()))
        });
        self.dma.retain(|name, _| output_names.contains(name));
        self.image_copy.cleanup();
    }

    fn cancel(&mut self) {
        self.pending.clear();
        self.pending_bytes = 0;
        self.modern_sessions.clear();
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
        self.pending_bytes = self
            .pending
            .iter()
            .map(|request| request.target.byte_len())
            .sum();
    }
}

#[derive(Debug)]
struct CaptureAuthorization {
    session_active: bool,
    lock_active: bool,
}

impl Default for CaptureAuthorization {
    fn default() -> Self {
        Self {
            session_active: true,
            lock_active: false,
        }
    }
}

impl CaptureAuthorization {
    fn allowed(&self) -> bool {
        self.session_active && !self.lock_active
    }
}

pub(crate) struct CaptureRequest {
    pub(crate) target: CaptureTarget,
    pub(crate) buffer: CaptureBuffer,
    pub(crate) mode: CaptureMode,
    completion: Option<CaptureCompletion>,
}

impl CaptureRequest {
    fn modern(target: CaptureTarget, buffer: CaptureBuffer, frame: Frame) -> Self {
        Self {
            target,
            buffer,
            mode: CaptureMode::Immediate,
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

    pub(crate) fn fail(mut self, stopped: bool) {
        let Some(completion) = self.completion.take() else {
            return;
        };
        match completion {
            CaptureCompletion::Modern(frame) => frame.fail(if stopped {
                CaptureFailureReason::Stopped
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

impl State {
    pub(crate) fn update_capture_dma_configs(&mut self, configs: Vec<(String, CaptureDmaConfig)>) {
        self.capture.generation = self.capture.generation.wrapping_add(1);
        self.capture.dma = configs.into_iter().collect();
        for session in &self.capture.modern_sessions {
            if let Some(constraints) = modern::constraints_for(self, &session.source()) {
                session.update_constraints(constraints);
            }
        }
    }

    pub(crate) fn take_pending_captures(&mut self) -> Vec<CaptureRequest> {
        self.capture.take_pending()
    }

    pub(crate) fn requeue_capture(&mut self, request: CaptureRequest) {
        let _ = self.capture.queue(request);
    }

    pub(crate) fn suspend_capture(&mut self) {
        self.capture.authorization.session_active = false;
        self.capture.generation = self.capture.generation.wrapping_add(1);
        self.capture.cancel();
    }

    pub(crate) fn resume_capture(&mut self) {
        self.capture.authorization.session_active = true;
    }

    pub(crate) fn capture_authorized(&self) -> bool {
        self.capture.authorized()
    }

    pub(crate) fn capture_scanout_blocked_outputs(&self) -> Vec<String> {
        let mut names = self
            .capture
            .modern_sessions
            .iter()
            .filter_map(|session| modern::source_output(&session.source()))
            .map(|output| output.name())
            .chain(
                self.capture
                    .pending
                    .iter()
                    .map(|request| request.target.output_name.clone()),
            )
            .collect::<Vec<_>>();
        if self.capture.wlr_frame_count > 0 {
            names.extend(
                self.outputs
                    .iter()
                    .map(|registered| registered.output.name()),
            );
        }
        names.sort_unstable();
        names.dedup();
        names
    }

    pub(in crate::protocol) fn suspend_capture_for_lock(&mut self) {
        self.capture.authorization.lock_active = true;
        self.capture.generation = self.capture.generation.wrapping_add(1);
        self.capture.cancel();
    }

    pub(in crate::protocol) fn resume_capture_after_unlock(&mut self) {
        self.capture.authorization.lock_active = false;
    }

    pub(crate) fn has_capture_output_name(&self, name: &str) -> bool {
        self.outputs
            .iter()
            .any(|registered| registered.output.name() == name)
    }

    pub(in crate::protocol) fn sync_capture_outputs(&mut self) {
        let names = self
            .outputs
            .iter()
            .map(|output| output.output.name())
            .collect::<Vec<_>>();
        self.capture.retain_outputs(&names);
    }

    pub(crate) fn capture_output(&self, output: &WlOutput) -> Option<Output> {
        let output = Output::from_resource(output)?;
        self.outputs
            .iter()
            .any(|registered| registered.output == output)
            .then_some(output)
    }

    fn queue_capture(&mut self, request: CaptureRequest) -> Option<CaptureRequest> {
        let damage = matches!(request.mode, CaptureMode::Damage(_));
        let result = self.capture.queue(request);
        if damage && result.is_none() {
            self.redraw_requested = true;
        }
        result
    }

    fn capture_dma(&self, output_name: &str) -> Option<&CaptureDmaConfig> {
        self.capture.dma.get(output_name)
    }

    fn capture_session_available(&self) -> bool {
        self.capture.authorized()
            && self.capture.modern_sessions.len() + self.capture.wlr_manager_count
                < MAX_CAPTURE_SESSIONS
    }
}

#[cfg(test)]
mod tests {
    use super::CaptureAuthorization;

    #[test]
    fn lock_and_session_pause_reasons_compose_without_reauthorizing_capture() {
        let mut authorization = CaptureAuthorization::default();
        assert!(authorization.allowed());

        authorization.lock_active = true;
        assert!(!authorization.allowed());

        authorization.session_active = false;
        authorization.lock_active = false;
        assert!(!authorization.allowed());

        authorization.session_active = true;
        assert!(authorization.allowed());
    }
}
