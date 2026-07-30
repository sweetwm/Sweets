use tracing::warn;

use crate::ipc::{ObservedState, ObservedView};

use super::super::RuntimeState;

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

    pub(super) fn ipc_observed_state(&self) -> Result<ObservedState, sweets_ipc::IpcError> {
        let views = self.ipc_views()?;
        let focus = views.iter().find(|view| view.active).map(|view| view.id);
        let views = views
            .into_iter()
            .map(|view| ObservedView {
                id: view.id,
                workspace: view.workspace,
                output: view.output,
                floating: view.floating,
                maximized: view.maximized,
                minimized: view.minimized,
                fullscreen: view.fullscreen,
                urgent: view.urgent,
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
