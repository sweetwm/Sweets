use tracing::warn;

use crate::ipc::{ObservedState, ObservedView};

use super::{RuntimeState, bounded_count};

impl RuntimeState {
    pub(crate) fn publish_ipc_events(
        &mut self,
        handle: &calloop::LoopHandle<'static, RuntimeState>,
    ) {
        if !self.ipc.has_subscribers() {
            return;
        }
        let observed = match self.ipc_observed_state() {
            Ok(observed) => observed,
            Err(error) => {
                warn!(
                    code = error.code.as_str(),
                    message = error.message,
                    "skipped IPC event observation"
                );
                self.ipc.refresh_interests(handle);
                return;
            }
        };
        self.ipc.publish(observed, handle);
    }

    pub(super) fn synchronize_ipc_sequence(
        &mut self,
        handle: &calloop::LoopHandle<'static, RuntimeState>,
    ) -> Result<u64, sweets_ipc::IpcError> {
        if self.ipc.has_subscribers() {
            let observed = self.ipc_observed_state()?;
            self.ipc.publish(observed, handle);
        }
        Ok(self.ipc.sequence())
    }

    pub(super) fn ipc_replay_events(
        &mut self,
        query: sweets_ipc::EventReplayQuery,
        handle: &calloop::LoopHandle<'static, RuntimeState>,
    ) -> Result<sweets_ipc::EventReplay, sweets_ipc::IpcError> {
        super::validate_event_filters(&query.filters, "event replay")?;
        self.synchronize_ipc_sequence(handle)?;
        self.ipc.replay_events(query)
    }

    pub(super) fn ipc_resume_events(
        &mut self,
        query: sweets_ipc::EventReplayQuery,
        handle: &calloop::LoopHandle<'static, RuntimeState>,
    ) -> Result<sweets_ipc::EventResumeAck, sweets_ipc::IpcError> {
        super::validate_event_filters(&query.filters, "event resume")?;
        self.synchronize_ipc_sequence(handle)?;
        self.ipc.resume_events(query)
    }

    pub(super) fn ipc_observed_state(&self) -> Result<ObservedState, sweets_ipc::IpcError> {
        let view_snapshots = self.compositor.ipc_view_snapshots();
        bounded_count(
            view_snapshots.len(),
            sweets_ipc::MAX_VIEWS,
            "view event observation",
        )?;
        let focus = view_snapshots
            .iter()
            .find(|view| view.active)
            .map(|view| sweets_ipc::ViewId(view.id.number()));
        let views = view_snapshots
            .into_iter()
            .map(|view| ObservedView {
                id: sweets_ipc::ViewId(view.id.number()),
                workspace: super::ipc_workspace_location(view.workspace),
                output: view
                    .output_name
                    .map(|name| sweets_ipc::OutputId(super::bounded(&name))),
                floating: view.floating,
                maximized: view.maximized,
                minimized: view.minimized,
                fullscreen: view.fullscreen,
                urgent: view.urgent,
                target: view.target,
            })
            .collect();
        Ok(ObservedState {
            focus,
            views,
            workspaces: self.ipc_workspaces()?,
            outputs: self.ipc_outputs()?,
            inputs: self.ipc_inputs()?,
            config: self.active_config.ipc_snapshot(),
            locked: self.compositor.is_session_locked(),
            shutdown_requested: self.shutdown_requested,
        })
    }
}
