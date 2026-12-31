use std::time::{Duration, Instant};

use smithay::{output::Output, reexports::wayland_server::protocol::wl_output::WlOutput};

use super::{
    CaptureDmaConfig, CaptureMode, CaptureRequest, CaptureScene, CaptureTarget,
    MAX_CAPTURE_SESSIONS, modern,
};
use crate::protocol::State;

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

    pub(crate) fn sync_view_capture_constraints(&mut self) {
        if self.capture.modern_sessions.is_empty() {
            return;
        }
        let sessions = std::mem::take(&mut self.capture.modern_sessions);
        let previous_count = sessions.len();
        let mut retained = Vec::with_capacity(sessions.len());
        for session in sessions {
            let source = session.source();
            let Some(_view_id) = modern::source_view(&source) else {
                retained.push(session);
                continue;
            };
            let Some(constraints) = modern::constraints_for(self, &source) else {
                continue;
            };
            let constraints_changed = session
                .current_constraints()
                .is_none_or(|current| !modern::constraints_match(&current, &constraints));
            if constraints_changed {
                session.update_constraints(constraints);
            }
            retained.push(session);
        }
        self.capture.modern_sessions = retained;
        self.redraw_requested |= self.capture.modern_sessions.len() != previous_count;
        self.capture.image_copy.cleanup();
    }

    pub(crate) fn take_pending_captures(&mut self) -> Vec<CaptureRequest> {
        self.capture.take_pending()
    }

    pub(crate) fn active_capture_damage_streams(&self) -> Vec<u64> {
        self.capture.active_streams()
    }

    pub(crate) fn requeue_capture(&mut self, request: CaptureRequest) {
        let _ = self.capture.queue(request);
    }

    pub(crate) fn suspend_capture(&mut self) {
        self.redraw_requested |= !self.capture.modern_sessions.is_empty();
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

    pub(crate) fn capture_snapshots(&self) -> Vec<sweets_ipc::CaptureSnapshot> {
        if !self.capture.authorized() {
            return Vec::new();
        }
        let mut captures = self
            .capture
            .modern_sessions
            .iter()
            .filter_map(|session| session.user_data().get::<sweets_ipc::CaptureSnapshot>())
            .chain(
                self.capture
                    .wlr_stream_references
                    .0
                    .values()
                    .filter_map(|stream| stream.capture.as_ref()),
            )
            .cloned()
            .collect::<Vec<_>>();
        captures.sort_unstable_by_key(|capture| capture.id);
        captures
    }

    pub(crate) fn external_capture_on_output(&self, output: &str) -> bool {
        self.capture.authorized()
            && (self
                .capture
                .pending
                .iter()
                .any(|request| request.target.output_name == output)
                || self
                    .capture
                    .modern_sessions
                    .iter()
                    .filter_map(|session| session.user_data().get::<sweets_ipc::CaptureSnapshot>())
                    .chain(
                        self.capture
                            .wlr_stream_references
                            .0
                            .values()
                            .filter_map(|stream| stream.capture.as_ref()),
                    )
                    .any(|capture| match &capture.target {
                        sweets_ipc::CaptureTarget::Output(id) => id.0 == output,
                        sweets_ipc::CaptureTarget::Window(id) => {
                            self.shell.capture_view_on_output(id.0, output)
                        }
                    }))
    }

    /// live window sessions only, output capture does not identify a window
    pub(crate) fn captured_view_ids(&self) -> Vec<crate::desktop::ViewId> {
        if !self.capture.authorized() {
            return Vec::new();
        }
        self.capture
            .modern_sessions
            .iter()
            .filter_map(|session| modern::source_view(&session.source()))
            .collect()
    }

    pub(in crate::protocol) fn window_capture_demand(
        &self,
        interval: Duration,
    ) -> Vec<crate::desktop::ViewId> {
        if self.capture.modern_sessions.is_empty() || !self.capture.authorized() {
            return Vec::new();
        }
        let now = Instant::now();
        self.capture
            .modern_sessions
            .iter()
            .filter(|session| {
                let data = session.user_data();
                data.get::<sweets_ipc::CaptureSnapshot>()
                    .zip(data.get::<modern::SessionDemand>())
                    .is_some_and(|(capture, demand)| {
                        // a request that still waits is asking for the next frame
                        let waiting = CaptureMode::Damage(capture.id);
                        if self
                            .capture
                            .pending
                            .iter()
                            .any(|request| request.mode == waiting)
                        {
                            demand.request(now);
                        }
                        demand.requested(now, interval)
                    })
            })
            .filter_map(|session| modern::source_view(&session.source()))
            .collect()
    }

    pub(crate) fn stop_capture_after_renderer_stall(&mut self) {
        self.redraw_requested |= !self.capture.modern_sessions.is_empty();
        self.capture.authorization.renderer_healthy = false;
        self.capture.generation = self.capture.generation.wrapping_add(1);
        for request in self.capture.take_pending() {
            request.fail(false);
        }
    }

    pub(in crate::protocol) fn suspend_capture_for_lock(&mut self) {
        self.redraw_requested |= !self.capture.modern_sessions.is_empty();
        self.capture.authorization.lock_active = true;
        self.capture.generation = self.capture.generation.wrapping_add(1);
        self.capture.cancel();
        self.invalidate_capture_and_scene_resources();
    }

    pub(in crate::protocol) fn resume_capture_after_unlock(&mut self) {
        self.invalidate_capture_and_scene_resources();
        self.capture.authorization.lock_active = false;
    }

    pub(crate) fn capture_scene_for_target(
        &mut self,
        target: &CaptureTarget,
        purpose: crate::capture::ScenePurpose,
    ) -> Option<CaptureScene> {
        let Some(view_id) = target.view_id() else {
            let may_reuse_display = !self.redraw_requested
                && !self.outputs.iter().any(|output| output.needs_redraw)
                && !self.output_scene_is_blocked(&target.output_name, purpose);
            return Some(CaptureScene {
                elements: self.scene_elements(purpose),
                cursor_offset: Some((0.0, 0.0).into()),
                may_reuse_display,
            });
        };
        let scene = self.shell.view_capture_scene(view_id, purpose)?;
        let mut current = self.capture_target_for_view_scene(&scene)?;
        current.include_cursor = target.include_cursor;
        (current == *target).then_some(CaptureScene {
            may_reuse_display: false,
            elements: scene.elements,
            cursor_offset: scene.cursor_offset,
        })
    }

    /// whether a block-out rule replaces anything drawn on one output in this
    /// scene
    fn output_scene_is_blocked(
        &self,
        output_name: &str,
        purpose: crate::capture::ScenePurpose,
    ) -> bool {
        purpose.may_block()
            && (self.shell.has_capture_block_out(purpose)
                || self.layers.has_capture_block_out(purpose)
                || self.switcher_preview_is_blocked(output_name, purpose))
    }

    pub(crate) fn capture_target_available(&self, target: &CaptureTarget) -> bool {
        let Some(view_id) = target.view_id() else {
            return self
                .outputs
                .iter()
                .any(|registered| target.matches_output(&registered.output));
        };
        // geometry only: a block-out replaces a view's content, never its
        // rectangle, and a blocked window is still a live capture source.
        self.shell
            .view_capture_scene(view_id, crate::capture::ScenePurpose::Display)
            .and_then(|scene| {
                let mut current = self.capture_target_for_view_scene(&scene)?;
                current.include_cursor = target.include_cursor;
                Some(current)
            })
            .is_some_and(|current| current == *target)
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

    pub(super) fn queue_capture(&mut self, request: CaptureRequest) -> Option<CaptureRequest> {
        let refused = self.capture.queue(request);
        if let Some(request) = &refused {
            tracing::debug!(
                output = request.target.output_name,
                mode = ?request.mode,
                "refused a capture request"
            );
        }
        refused
    }

    pub(super) fn capture_dma(&self, output_name: &str) -> Option<&CaptureDmaConfig> {
        self.capture.dma.get(output_name)
    }

    pub(super) fn capture_target_for_view(
        &self,
        view_id: crate::desktop::ViewId,
    ) -> Option<CaptureTarget> {
        // geometry only, for the reason `capture_target_available` records
        let scene = self
            .shell
            .view_capture_scene(view_id, crate::capture::ScenePurpose::Display)?;
        self.capture_target_for_view_scene(&scene)
    }

    fn capture_target_for_view_scene(
        &self,
        scene: &crate::shell::ViewCaptureScene,
    ) -> Option<CaptureTarget> {
        let output = self
            .outputs
            .iter()
            .find(|registered| registered.output.name() == scene.output_name)?;
        CaptureTarget::view(&output.output, scene.view_id, scene.logical_size).ok()
    }

    pub(super) fn capture_session_available(&self) -> bool {
        self.capture.authorized()
            && self.capture.modern_sessions.len() + self.capture.wlr_manager_count
                < MAX_CAPTURE_SESSIONS
    }
}

#[cfg(test)]
mod tests {
    use super::super::CaptureAuthorization;

    #[test]
    fn lock_session_and_renderer_failures_compose_without_reauthorizing_capture() {
        let mut authorization = CaptureAuthorization::default();
        assert!(authorization.allowed());

        authorization.lock_active = true;
        assert!(!authorization.allowed());

        authorization.session_active = false;
        authorization.lock_active = false;
        assert!(!authorization.allowed());

        authorization.session_active = true;
        assert!(authorization.allowed());

        authorization.renderer_healthy = false;
        assert!(!authorization.allowed());
        authorization.session_active = false;
        authorization.renderer_healthy = true;
        assert!(!authorization.allowed());
    }
}
