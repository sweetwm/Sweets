use std::{
    collections::VecDeque,
    rc::Rc,
    time::{Duration, Instant},
};

use calloop::ping::{Ping, make_ping};
use smithay::backend::renderer::gles::GlesMapping;
use tracing::{debug, warn};

use super::{ResultContext, RuntimeError, State, capture::capture_completion_is_current};
use crate::protocol::CaptureRequest;

// yield between bounded copies, without delaying an otherwise idle compositor
const COPY_CHUNK_BYTES: usize = 1024 * 1024;

struct ReadbackJob {
    request: CaptureRequest,
    mapping: Rc<GlesMapping>,
    generation: u64,
    offset: usize,
    length: usize,
    started: Instant,
    submitted_at: Instant,
    longest_chunk: Duration,
}

#[derive(Default)]
pub(super) struct CaptureReadbacks {
    jobs: VecDeque<ReadbackJob>,
    ping: Option<Ping>,
}

impl State {
    pub(super) fn queue_capture_readback(
        &mut self,
        request: CaptureRequest,
        mapping: Rc<GlesMapping>,
        submitted_at: Instant,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        if self.capture_readbacks.ping.is_none() {
            let (ping, source) = make_ping().context("creating the capture readback wakeup")?;
            loop_handle
                .insert_source(source, |(), _, state| state.copy_capture_chunk())
                .map_err(calloop::Error::from)
                .context("registering the capture readback wakeup")?;
            self.capture_readbacks.ping = Some(ping);
        }
        let Ok(length) = usize::try_from(request.target.byte_len()) else {
            self.fail_capture_copy(request, false);
            return Ok(());
        };
        let generation = self.capture_engine.generation();
        let jobs = &mut self.capture_readbacks.jobs;
        let position = jobs
            .iter()
            .position(|job| job.submitted_at > submitted_at)
            .unwrap_or(jobs.len());
        jobs.insert(
            position,
            ReadbackJob {
                request,
                mapping,
                generation,
                offset: 0,
                length,
                started: Instant::now(),
                submitted_at,
                longest_chunk: Duration::ZERO,
            },
        );
        // CPU copies retain the same bounded slots as pending GPU fences
        self.capture_engine.begin_sync();
        self.wake_capture_readback();
        Ok(())
    }

    fn copy_capture_chunk(&mut self) {
        let Some(mut job) = self.capture_readbacks.jobs.pop_front() else {
            return;
        };
        if !capture_completion_is_current(
            self.capture_engine.generation(),
            job.generation,
            self.capture_authorized(),
            self.capture_target_available(&job.request.target),
        ) {
            debug!(
                output = job.request.target.output_name,
                copied_bytes = job.offset,
                "discarded stale capture readback"
            );
            self.capture_engine.finish_sync();
            let target_changed = !self.capture_target_available(&job.request.target);
            job.request.fail(target_changed);
        } else {
            let end = (job.offset + COPY_CHUNK_BYTES).min(job.length);
            let started = Instant::now();
            let outcome = self.backend.finish_capture_readback(
                &job.request.target,
                &job.request.buffer,
                &job.mapping,
                job.offset..end,
            );
            job.longest_chunk = job.longest_chunk.max(started.elapsed());
            match outcome {
                Ok(true) if end < job.length => {
                    job.offset = end;
                    self.capture_readbacks.jobs.push_front(job);
                }
                Ok(true) => {
                    debug!(
                        output = job.request.target.output_name,
                        elapsed_us = job.started.elapsed().as_micros(),
                        longest_chunk_us = job.longest_chunk.as_micros(),
                        bytes = job.length,
                        "completed capture SHM readback"
                    );
                    self.capture_engine.finish_sync();
                    job.request.success(true);
                }
                Ok(false) => {
                    self.capture_engine.finish_sync();
                    self.fail_capture_copy(job.request, true);
                }
                Err(error) => {
                    warn!(output = job.request.target.output_name, %error, "screen capture readback failed");
                    self.capture_engine.finish_sync();
                    self.fail_capture_copy(job.request, false);
                }
            }
        }
        self.wake_capture_readback();
    }

    fn wake_capture_readback(&self) {
        if !self.capture_readbacks.jobs.is_empty()
            && let Some(ping) = &self.capture_readbacks.ping
        {
            ping.ping();
        }
    }
}
