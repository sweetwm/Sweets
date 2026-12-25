use tracing::{info, warn};

use crate::ipc::{
    ObservationFailureTransition, ObservedState, ObservedWindow, ObservedWindowMetadata,
};
use crate::shell::ToplevelSnapshot;

use super::{State, bounded_count};

impl State {
    pub(crate) fn publish_ipc_events(&mut self, handle: &calloop::LoopHandle<'static, State>) {
        self.ipc.watch_queued_replies(handle);
        self.update_input_activity(handle);
        if !self.ipc.has_subscribers() {
            return;
        }
        let observed = match self.try_ipc_observed_state() {
            Ok(observed) => observed,
            Err(_) => {
                self.ipc.refresh_interests(handle);
                return;
            }
        };
        self.publish_observed_ipc_state(observed, handle);
    }

    pub(super) fn synchronize_ipc_sequence(
        &mut self,
        handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<u64, sweets_ipc::IpcError> {
        self.update_input_activity(handle);
        if self.ipc.has_subscribers() {
            let observed = self.try_ipc_observed_state()?;
            self.publish_observed_ipc_state(observed, handle);
        }
        Ok(self.ipc.sequence())
    }

    fn try_ipc_observed_state(&mut self) -> Result<ObservedState, sweets_ipc::IpcError> {
        match self.ipc_observed_state() {
            Ok(observed) => Ok(observed),
            Err(error) => {
                if self.ipc.note_observation_failure() == ObservationFailureTransition::Entered {
                    warn!(
                        code = error.code.as_str(),
                        message = error.message,
                        "IPC event observation suspended"
                    );
                }
                Err(error)
            }
        }
    }

    fn publish_observed_ipc_state(
        &mut self,
        observed: ObservedState,
        handle: &calloop::LoopHandle<'static, State>,
    ) {
        if let Some(failed_attempts) = self.ipc.finish_observation_recovery() {
            info!(
                failed_attempts = failed_attempts.get(),
                "IPC event observation resumed"
            );
        }
        self.ipc.publish(observed, handle);
    }

    pub(super) fn ipc_replay_events(
        &mut self,
        query: sweets_ipc::EventReplayQuery,
        handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<sweets_ipc::EventReplay, sweets_ipc::IpcError> {
        super::validate_event_filters(&query.filters, "event replay")?;
        self.synchronize_ipc_sequence(handle)?;
        self.ipc.replay_events(query)
    }

    pub(super) fn ipc_resume_events(
        &mut self,
        query: sweets_ipc::EventReplayQuery,
        handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<sweets_ipc::EventResumeAck, sweets_ipc::IpcError> {
        super::validate_event_filters(&query.filters, "event resume")?;
        self.synchronize_ipc_sequence(handle)?;
        self.ipc.resume_events(query)
    }

    pub(super) fn ipc_observed_state(&mut self) -> Result<ObservedState, sweets_ipc::IpcError> {
        let view_snapshots = self.ipc_view_snapshots();
        bounded_count(
            view_snapshots.len(),
            sweets_ipc::MAX_WINDOWS,
            "window event observation",
        )?;
        let focus = view_snapshots
            .iter()
            .find(|view| view.active)
            .map(|view| sweets_ipc::WindowId(view.id.number()));
        let groups = self.ipc_group_memberships();
        let scrolling = self.ipc_scrolling_positions();
        let windows = view_snapshots
            .iter()
            .map(|view| {
                observed_window(
                    view,
                    groups.get(&view.id).copied(),
                    scrolling.get(&view.id).copied(),
                    self.ipc_toplevel_identifier(view.id),
                )
            })
            .collect();
        let metadata = view_snapshots
            .iter()
            .map(observed_window_metadata)
            .collect();
        Ok(ObservedState {
            scratchpads: self.ipc_scratchpads()?,
            captures: self.ipc_captures()?,
            focus,
            windows,
            metadata,
            layers: self.ipc_layers()?,
            workspaces: self.ipc_workspaces()?,
            outputs: self.ipc_outputs()?,
            inputs: self.ipc_inputs()?,
            keyboard: self.ipc_keyboard()?,
            status: self.ipc_runtime_status(),
            config: self.active_config.ipc_reload_event(),
            locked: self.is_session_locked(),
            shutdown_requested: self.shutdown_requested,
        })
    }
}

fn observed_window(
    view: &ToplevelSnapshot,
    group: Option<crate::desktop::GroupMembership>,
    scrolling: Option<crate::desktop::ScrollingPosition>,
    toplevel_identifier: Option<&str>,
) -> ObservedWindow {
    ObservedWindow {
        id: sweets_ipc::WindowId(view.id.number()),
        parent: view
            .parent
            .map(|parent| sweets_ipc::WindowId(parent.number())),
        toplevel_identifier: toplevel_identifier.map(str::to_owned),
        workspace: super::ipc_workspace_location(
            view.workspace,
            view.special_name.as_ref(),
            view.scratchpad_name.as_ref(),
        ),
        output: view
            .output_name
            .as_deref()
            .map(|name| sweets_ipc::OutputId(super::bounded(name))),
        focus_recency: view.focus_recency,
        floating: view.floating,
        scrolling: scrolling.map(Into::into),
        group: group.map(super::snapshots::window_group_snapshot),
        pinned: view.pinned,
        maximized: view.maximized,
        minimized: view.minimized,
        fullscreen: view.fullscreen,
        windowed_fullscreen: view.windowed_fullscreen,
        urgent: view.urgent,
        unresponsive: view.unresponsive,
        keep_awake: view.keep_awake,
        target: view.target,
    }
}

/// projects the metadata exactly as the singular `window` query publishes it, so
/// a change the published snapshot would truncate away raises no event.
fn observed_window_metadata(view: &ToplevelSnapshot) -> ObservedWindowMetadata {
    ObservedWindowMetadata {
        id: sweets_ipc::WindowId(view.id.number()),
        title: view.title.as_deref().map(super::bounded),
        app_id: view.app_id.as_deref().map(super::bounded),
        class: view.class.as_deref().map(super::bounded),
        instance: view.instance.as_deref().map(super::bounded),
        icon: view.icon.as_ref().map(crate::shell::ViewIcon::revision),
    }
}
