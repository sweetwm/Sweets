use std::{
    collections::HashMap,
    os::fd::OwnedFd,
    rc::Rc,
    time::{Duration, Instant},
};

use calloop::{
    Interest, Mode, PostAction, RegistrationToken,
    generic::Generic,
    timer::{TimeoutAction, Timer},
};
use smithay::backend::renderer::{gles::GlesMapping, sync::SyncPoint};
use tracing::{debug, error, warn};

use crate::capture::{BatchReadbacks, CaptureMode, CaptureOutcome, MAX_PENDING_CAPTURES};

use super::{ResultContext, RuntimeError, State};

const CAPTURE_FENCE_POLL_INTERVAL: Duration = Duration::from_millis(1);
const CAPTURE_FENCE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct CaptureFenceId(u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CaptureFenceWait {
    Exported,
    Polled,
}

impl CaptureFenceWait {
    fn as_str(self) -> &'static str {
        match self {
            Self::Exported => "exported-fd",
            Self::Polled => "egl-poll",
        }
    }
}

pub(super) struct CaptureFencePayload {
    request: crate::protocol::CaptureRequest,
    sync: SyncPoint,
    readback: Option<Rc<GlesMapping>>,
    generation: u64,
    submitted_at: Instant,
}

struct CaptureFenceJob<T> {
    payload: T,
    output: String,
    wait: CaptureFenceWait,
    started_at: Instant,
    completion_token: Option<RegistrationToken>,
    deadline_token: Option<RegistrationToken>,
    timed_out: bool,
}

struct CaptureFenceTimeout {
    output: String,
    wait: CaptureFenceWait,
    elapsed: Duration,
    completion_token: Option<RegistrationToken>,
    entered_stall: bool,
}

pub(super) struct CaptureFenceLedger<T> {
    next_id: u64,
    jobs: HashMap<CaptureFenceId, CaptureFenceJob<T>>,
    stalled: bool,
}

impl<T> Default for CaptureFenceLedger<T> {
    fn default() -> Self {
        Self {
            next_id: 0,
            jobs: HashMap::new(),
            stalled: false,
        }
    }
}

impl<T> CaptureFenceLedger<T> {
    fn insert(
        &mut self,
        payload: T,
        output: String,
        wait: CaptureFenceWait,
        started_at: Instant,
    ) -> CaptureFenceId {
        let id = loop {
            self.next_id = self.next_id.wrapping_add(1).max(1);
            let candidate = CaptureFenceId(self.next_id);
            if !self.jobs.contains_key(&candidate) {
                break candidate;
            }
        };
        self.jobs.insert(
            id,
            CaptureFenceJob {
                payload,
                output,
                wait,
                started_at,
                completion_token: None,
                deadline_token: None,
                timed_out: false,
            },
        );
        id
    }

    fn set_completion_token(&mut self, id: CaptureFenceId, token: RegistrationToken) {
        if let Some(job) = self.jobs.get_mut(&id) {
            job.completion_token = Some(token);
        }
    }

    fn set_deadline_token(&mut self, id: CaptureFenceId, token: RegistrationToken) {
        if let Some(job) = self.jobs.get_mut(&id) {
            job.deadline_token = Some(token);
        }
    }

    fn job(&self, id: CaptureFenceId) -> Option<&CaptureFenceJob<T>> {
        self.jobs.get(&id)
    }

    fn take_completed(&mut self, id: CaptureFenceId) -> Option<CaptureFenceJob<T>> {
        if self.jobs.get(&id).is_none_or(|job| job.timed_out) {
            return None;
        }
        self.jobs.remove(&id)
    }

    fn timeout(&mut self, id: CaptureFenceId, now: Instant) -> Option<CaptureFenceTimeout> {
        let job = self.jobs.get_mut(&id)?;
        if job.timed_out {
            return None;
        }
        job.timed_out = true;
        job.deadline_token = None;
        let entered_stall = !self.stalled;
        self.stalled = true;
        Some(CaptureFenceTimeout {
            output: job.output.clone(),
            wait: job.wait,
            elapsed: now.saturating_duration_since(job.started_at),
            completion_token: job.completion_token.take(),
            entered_stall,
        })
    }

    fn is_stalled(&self) -> bool {
        self.stalled
    }
}

pub(super) type CaptureFenceJobs = CaptureFenceLedger<CaptureFencePayload>;

fn capture_fence_wait(sync: &SyncPoint) -> (CaptureFenceWait, Option<OwnedFd>) {
    match sync.export() {
        Some(fd) => (CaptureFenceWait::Exported, Some(fd)),
        None => (CaptureFenceWait::Polled, None),
    }
}

impl State {
    pub(super) fn capture_copy_pending_on_output(&self, output: &str) -> bool {
        self.capture_fences
            .jobs
            .values()
            .any(|job| job.output == output)
    }

    pub(super) fn process_pending_captures(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        let outputs = self.backend.outputs();
        let output_names = outputs
            .iter()
            .map(|(output, _)| output.name())
            .collect::<Vec<_>>();
        let active_streams = self.active_capture_damage_streams();
        self.capture_engine.retain_outputs(&output_names);
        self.capture_engine.retain_streams(&active_streams);

        let requests = self.take_pending_captures();
        if requests.is_empty() {
            return Ok(());
        }
        if self.capture_fences.is_stalled() {
            for request in requests {
                request.fail(false);
            }
            return Ok(());
        }
        let cursor = self.cursor_snapshot();
        let swap_incomplete = self.presentation_swap_is_incomplete();
        // No client dispatch occurs before this batch's submissions finish.
        let mut batch = BatchReadbacks::default();
        for request in requests {
            if request.target.view_id().is_none() && !self.capture_target_available(&request.target)
            {
                debug!(
                    output = request.target.output_name,
                    "discarded a capture with obsolete output geometry"
                );
                request.fail(true);
                continue;
            }
            if swap_incomplete && request.target.view_id().is_none() {
                debug!(
                    output = request.target.output_name,
                    "deferred output capture until the presentation swap completes"
                );
                self.requeue_capture(request);
                continue;
            }
            if self.capture_engine.in_flight() == MAX_PENDING_CAPTURES {
                self.requeue_capture(request);
                continue;
            }
            let submitted_at = Instant::now();
            let mut target = request.target.clone();
            if target.view_id().is_none()
                && let Some((output, size)) = outputs
                    .iter()
                    .find(|(output, _)| output.name() == target.output_name)
                && cursor.is_absent_on(crate::rendering::output_geometry(
                    output.current_location(),
                    *size,
                ))
            {
                target.include_cursor = false;
            }
            // a window can change while its output draws nothing
            let drawn = target
                .view_id()
                .is_none()
                .then(|| self.drawn_frames(&target.output_name))
                .flatten();
            if let (CaptureMode::Damage(stream), Some(frame)) = (request.mode, drawn)
                && self.capture_engine.has_seen(stream, &target, frame)
            {
                self.requeue_capture(request);
                continue;
            }
            let share_readback = request.mode == CaptureMode::Immediate
                && target.view_id().is_none()
                && request.buffer.dmabuf().is_none();
            if share_readback
                && let Some(CaptureOutcome::Captured { sync, readback }) =
                    batch.get(&target, request.kind)
            {
                debug!(
                    output = target.output_name,
                    "reused capture pixels within the pending batch"
                );
                self.complete_capture_after_sync(
                    request,
                    sync,
                    readback,
                    submitted_at,
                    loop_handle,
                )?;
                continue;
            }
            let purpose = crate::capture::ScenePurpose::Capture(request.kind);
            let Some(scene) = self.capture_scene_for_target(&request.target, purpose) else {
                request.fail(true);
                continue;
            };
            let mut capture_cursor = cursor.clone();
            if let Some(offset) = scene.cursor_offset {
                capture_cursor.location += offset;
                if let Some(icon) = capture_cursor.dnd_icon.as_mut() {
                    icon.location += offset;
                }
            } else {
                target.include_cursor = false;
            }

            let render_started = Instant::now();
            let outcome = match request.mode {
                CaptureMode::Immediate => {
                    self.backend
                        .capture(&scene, &capture_cursor, &target, &request.buffer, None)
                }
                CaptureMode::Damage(stream) => {
                    let runtime = &mut **self;
                    let tracker = runtime.capture_engine.tracker(stream, &target);
                    let outcome = runtime.backend.capture(
                        &scene,
                        &capture_cursor,
                        &target,
                        &request.buffer,
                        Some(&mut *tracker),
                    );
                    if matches!(
                        outcome,
                        Ok(Some(
                            CaptureOutcome::NoDamage | CaptureOutcome::Captured { .. }
                        ))
                    ) {
                        tracker.seen_frame = drawn;
                    }
                    outcome
                }
            };
            debug!(
                output = request.target.output_name,
                cursor = target.include_cursor,
                elapsed_us = render_started.elapsed().as_micros(),
                "submitted capture pixels"
            );
            if share_readback && let Ok(Some(outcome)) = &outcome {
                batch.insert(target, request.kind, outcome);
            }
            match outcome {
                Ok(Some(CaptureOutcome::NoDamage | CaptureOutcome::Deferred)) => {
                    self.requeue_capture(request);
                }
                Ok(Some(CaptureOutcome::Captured { sync, readback })) => {
                    self.complete_capture_after_sync(
                        request,
                        sync,
                        readback,
                        submitted_at,
                        loop_handle,
                    )?;
                }
                Ok(None) => request.fail(true),
                Err(error) => {
                    warn!(
                        output = request.target.output_name,
                        %error,
                        "screen capture rendering failed"
                    );
                    self.fail_capture_copy(request, false);
                }
            }
        }
        self.complete_ready_capture_fences(None, loop_handle);
        Ok(())
    }

    pub(super) fn fail_capture_copy(
        &mut self,
        request: crate::protocol::CaptureRequest,
        target_changed: bool,
    ) {
        // Smithay records damage before the copy can fail.
        if let CaptureMode::Damage(stream) = request.mode {
            self.capture_engine.reset_stream_damage(stream);
        }
        request.fail(target_changed);
    }

    fn complete_ready_capture_fences(
        &mut self,
        active: Option<CaptureFenceId>,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) {
        let mut ready = self
            .capture_fences
            .jobs
            .iter()
            .filter(|(id, job)| {
                !job.timed_out && (Some(**id) == active || job.payload.sync.is_reached())
            })
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        ready.sort_unstable_by_key(|id| id.0);
        for id in ready {
            // active callback retires itself, other reached watchers can
            // be removed before their callbacks run
            if Some(id) != active
                && let Some(token) = self
                    .capture_fences
                    .jobs
                    .get_mut(&id)
                    .and_then(|job| job.completion_token.take())
            {
                loop_handle.remove(token);
            }
            self.complete_fenced_capture(id, loop_handle);
        }
    }

    fn complete_capture_after_sync(
        &mut self,
        request: crate::protocol::CaptureRequest,
        sync: Option<SyncPoint>,
        readback: Option<Rc<GlesMapping>>,
        submitted_at: Instant,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        let Some(sync) = sync else {
            return self.finish_capture_request(request, readback, submitted_at, loop_handle);
        };
        if sync.is_reached() {
            self.complete_ready_capture_fences(None, loop_handle);
            return self.finish_capture_request(request, readback, submitted_at, loop_handle);
        }

        let generation = self.capture_engine.generation();
        let output = request.target.output_name.clone();
        let (wait, sync_fd) = capture_fence_wait(&sync);
        let id = self.capture_fences.insert(
            CaptureFencePayload {
                request,
                sync,
                readback,
                generation,
                submitted_at,
            },
            output,
            wait,
            Instant::now(),
        );
        self.capture_engine.begin_sync();

        let completion_handle = loop_handle.clone();
        let completion_token = match sync_fd {
            Some(sync_fd) => loop_handle
                .insert_source(
                    Generic::new(sync_fd, Interest::READ, Mode::OneShot),
                    move |_, _, state| {
                        state.complete_ready_capture_fences(Some(id), &completion_handle);
                        Ok(PostAction::Remove)
                    },
                )
                .map_err(calloop::Error::from)
                .context("registering a capture render fence")?,
            None => loop_handle
                .insert_source(
                    Timer::from_duration(CAPTURE_FENCE_POLL_INTERVAL),
                    move |_, _, state| state.poll_capture_fence(id, &completion_handle),
                )
                .map_err(calloop::Error::from)
                .context("registering a capture render-fence poll")?,
        };
        self.capture_fences
            .set_completion_token(id, completion_token);

        let deadline_handle = loop_handle.clone();
        let deadline_token = loop_handle
            .insert_source(
                Timer::from_duration(CAPTURE_FENCE_TIMEOUT),
                move |_, _, state| {
                    state.timeout_capture_fence(id, &deadline_handle);
                    TimeoutAction::Drop
                },
            )
            .map_err(calloop::Error::from)
            .context("registering a capture render-fence deadline")?;
        self.capture_fences.set_deadline_token(id, deadline_token);
        Ok(())
    }

    fn poll_capture_fence(
        &mut self,
        id: CaptureFenceId,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> TimeoutAction {
        let Some(job) = self.capture_fences.job(id) else {
            return TimeoutAction::Drop;
        };
        if job.timed_out {
            return TimeoutAction::Drop;
        }
        if !job.payload.sync.is_reached() {
            return TimeoutAction::ToDuration(CAPTURE_FENCE_POLL_INTERVAL);
        }
        self.complete_ready_capture_fences(Some(id), loop_handle);
        TimeoutAction::Drop
    }

    fn complete_fenced_capture(
        &mut self,
        id: CaptureFenceId,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) {
        let Some(job) = self.capture_fences.take_completed(id) else {
            return;
        };
        if let Some(token) = job.deadline_token {
            loop_handle.remove(token);
        }
        let CaptureFencePayload {
            request,
            readback,
            generation,
            submitted_at,
            ..
        } = job.payload;
        self.capture_engine.finish_sync();
        if capture_completion_is_current(
            self.capture_engine.generation(),
            generation,
            self.capture_authorized(),
            self.capture_target_available(&request.target),
        ) {
            if let Err(error) =
                self.finish_capture_request(request, readback, submitted_at, loop_handle)
            {
                self.fatal_error = Some(error);
            }
        } else {
            let target_changed = !self.capture_target_available(&request.target);
            request.fail(target_changed);
        }
        if let Err(error) = self.display_handle.clone().flush_clients() {
            warn!(%error, "failed to flush completed screen capture");
        }
    }

    fn timeout_capture_fence(
        &mut self,
        id: CaptureFenceId,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) {
        let Some(timeout) = self.capture_fences.timeout(id, Instant::now()) else {
            return;
        };
        if let Some(token) = timeout.completion_token {
            loop_handle.remove(token);
        }
        if !timeout.entered_stall {
            return;
        }

        self.capture_engine.invalidate();
        self.stop_capture_after_renderer_stall();
        let backend = self.backend.name();
        error!(
            capture_fence_id = id.0,
            output = timeout.output,
            backend,
            fence_path = timeout.wait.as_str(),
            elapsed_ms = timeout.elapsed.as_millis(),
            "capture render fence timed out; stopping compositor to preserve client buffer ownership"
        );
        self.fatal_error = Some(RuntimeError::message(
            "capture render fence did not signal before its safety deadline",
        ));
        if let Err(error) = self.display_handle.clone().flush_clients() {
            warn!(%error, "failed to flush capture failures after render-fence timeout");
        }
    }

    fn finish_capture_request(
        &mut self,
        request: crate::protocol::CaptureRequest,
        readback: Option<Rc<GlesMapping>>,
        submitted_at: Instant,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        let Some(readback) = readback else {
            request.success(true);
            return Ok(());
        };
        self.queue_capture_readback(request, readback, submitted_at, loop_handle)
    }
}

pub(super) fn capture_completion_is_current(
    current_generation: u64,
    submitted_generation: u64,
    authorized: bool,
    target_available: bool,
) -> bool {
    current_generation == submitted_generation && authorized && target_available
}

#[cfg(test)]
mod tests {
    use std::{
        os::fd::OwnedFd,
        os::unix::net::UnixStream,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };

    use smithay::backend::renderer::sync::{Fence, Interrupted, SyncPoint};

    use super::{
        CaptureFenceLedger, CaptureFenceWait, capture_completion_is_current, capture_fence_wait,
    };

    #[test]
    fn lock_generation_rejects_a_capture_even_after_authorization_returns() {
        let submitted_generation = 8;
        assert!(capture_completion_is_current(
            8,
            submitted_generation,
            true,
            true
        ));
        assert!(!capture_completion_is_current(
            9,
            submitted_generation,
            false,
            true
        ));
        assert!(
            !capture_completion_is_current(9, submitted_generation, true, true),
            "unlocking must not reauthorize a pre-lock fence"
        );
    }

    #[derive(Debug)]
    struct NeverFence {
        exportable: bool,
        reader: Option<UnixStream>,
        _writer: Option<UnixStream>,
    }

    impl NeverFence {
        fn new(exportable: bool) -> Self {
            let (reader, writer) = exportable
                .then(UnixStream::pair)
                .transpose()
                .expect("create fake fence socket")
                .map_or((None, None), |(reader, writer)| {
                    (Some(reader), Some(writer))
                });
            Self {
                exportable,
                reader,
                _writer: writer,
            }
        }
    }

    impl Fence for NeverFence {
        fn is_signaled(&self) -> bool {
            false
        }

        fn wait(&self) -> Result<(), Interrupted> {
            Err(Interrupted)
        }

        fn is_exportable(&self) -> bool {
            self.exportable
        }

        fn export(&self) -> Option<OwnedFd> {
            self.reader
                .as_ref()
                .and_then(|reader| reader.try_clone().ok())
                .map(Into::into)
        }
    }

    struct DropProbe(Arc<AtomicBool>);

    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn fence_wait_path_distinguishes_exportable_and_polled_sync_points() {
        let exportable = SyncPoint::from(NeverFence::new(true));
        let polled = SyncPoint::from(NeverFence::new(false));

        let (wait, fd) = capture_fence_wait(&exportable);
        assert_eq!(wait, CaptureFenceWait::Exported);
        assert!(fd.is_some());
        let (wait, fd) = capture_fence_wait(&polled);
        assert_eq!(wait, CaptureFenceWait::Polled);
        assert!(fd.is_none());
        assert!(!exportable.is_reached());
        assert!(!polled.is_reached());
    }

    #[test]
    fn fence_timeout_retains_submitted_payload_and_is_single_shot() {
        let dropped = Arc::new(AtomicBool::new(false));
        let mut ledger = CaptureFenceLedger::default();
        let started_at = Instant::now();
        let id = ledger.insert(
            DropProbe(Arc::clone(&dropped)),
            "test-output".to_owned(),
            CaptureFenceWait::Polled,
            started_at,
        );

        let timeout = ledger
            .timeout(id, started_at + Duration::from_secs(2))
            .expect("first timeout enters stalled state");
        assert!(timeout.entered_stall);
        assert_eq!(timeout.elapsed, Duration::from_secs(2));
        assert!(ledger.is_stalled());
        assert!(ledger.take_completed(id).is_none());
        assert!(ledger.timeout(id, Instant::now()).is_none());
        assert!(!dropped.load(Ordering::SeqCst));

        drop(ledger);
        assert!(dropped.load(Ordering::SeqCst));
    }

    #[test]
    fn only_first_fence_timeout_enters_the_capture_stall() {
        let mut ledger = CaptureFenceLedger::default();
        let started_at = Instant::now();
        let first = ledger.insert(
            "first",
            "output-a".to_owned(),
            CaptureFenceWait::Exported,
            started_at,
        );
        let second = ledger.insert(
            "second",
            "output-b".to_owned(),
            CaptureFenceWait::Polled,
            started_at,
        );

        assert!(
            ledger
                .timeout(first, started_at + Duration::from_secs(2))
                .expect("first timeout")
                .entered_stall
        );
        assert!(
            !ledger
                .timeout(second, started_at + Duration::from_secs(2))
                .expect("second timeout")
                .entered_stall
        );
        assert!(ledger.take_completed(first).is_none());
        assert!(ledger.take_completed(second).is_none());
    }

    #[test]
    fn fence_completion_takes_payload_once_and_later_timeout_is_stale() {
        let mut ledger = CaptureFenceLedger::default();
        let id = ledger.insert(
            "payload",
            "test-output".to_owned(),
            CaptureFenceWait::Exported,
            Instant::now(),
        );

        assert_eq!(
            ledger.take_completed(id).map(|job| job.payload),
            Some("payload")
        );
        assert!(ledger.take_completed(id).is_none());
        assert!(ledger.timeout(id, Instant::now()).is_none());
        assert!(!ledger.is_stalled());
    }
}
