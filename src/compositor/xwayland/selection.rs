use smithay::{
    wayland::selection::{
        SelectionTarget,
        data_device::{
            SelectionRequestError as ClipboardRequestError, request_data_device_client_selection,
        },
        primary_selection::{
            SelectionRequestError as PrimaryRequestError, request_primary_client_selection,
        },
    },
    xwayland::xwm::XwmId,
};
use tracing::{debug, warn};

use super::State;

impl State {
    pub(crate) fn dispatch_x11_selection_transfers(&mut self) {
        for transfer in self.take_pending_x11_selection_transfers() {
            if !self.primary_selection_bridge_enabled(transfer.owner.target) {
                debug!(target = ?transfer.owner.target, "discarded disabled X11 primary selection transfer");
                continue;
            }
            let Some(xwm) = self.xwm_for_selection_transfer(transfer.owner.xwm) else {
                debug!(
                    xwm = ?transfer.owner.xwm,
                    target = ?transfer.owner.target,
                    "discarded selection transfer for an expired XWM generation"
                );
                continue;
            };
            if let Err(error) =
                xwm.send_selection(transfer.owner.target, transfer.mime_type, transfer.fd)
            {
                warn!(%error, target = ?transfer.owner.target, "failed to start X11 selection transfer");
            }
        }
    }

    pub(super) fn serve_wayland_selection_to_x11(
        &mut self,
        xwm: XwmId,
        target: SelectionTarget,
        mime_type: String,
        fd: std::os::fd::OwnedFd,
    ) {
        if !self.x11_selection_access_allowed(xwm, target) {
            debug!(
                ?xwm,
                ?target,
                "denied X11 selection read by focus or primary-selection policy"
            );
            return;
        }
        let selection_disappeared = match target {
            SelectionTarget::Clipboard => {
                match request_data_device_client_selection(self.seat(), mime_type, fd) {
                    Ok(()) => false,
                    Err(error) => {
                        debug!(?xwm, ?target, %error, "X11 selection read could not be served");
                        matches!(error, ClipboardRequestError::NoSelection)
                    }
                }
            }
            SelectionTarget::Primary => {
                match request_primary_client_selection(self.seat(), mime_type, fd) {
                    Ok(()) => false,
                    Err(error) => {
                        debug!(?xwm, ?target, %error, "X11 selection read could not be served");
                        matches!(error, PrimaryRequestError::NoSelection)
                    }
                }
            }
        };
        if selection_disappeared && let Some(xwm) = self.xwm_for_selection_transfer(xwm) {
            let _ = xwm.new_selection(target, None);
        }
    }
}

impl State {
    fn compositor_xwm_matches(&self, xwm: XwmId) -> bool {
        self.xwm_id() == Some(xwm)
    }
}

pub(super) fn allow_access(state: &State, xwm: XwmId, target: SelectionTarget) -> bool {
    if !state.primary_selection_bridge_enabled(target) {
        debug!(
            ?target,
            "declined XWayland primary selection access while bridge is disabled"
        );
        return false;
    }
    state.compositor_xwm_matches(xwm) && state.x11_selection_access_allowed(xwm, target)
}

pub(super) fn install(
    state: &mut State,
    xwm: XwmId,
    target: SelectionTarget,
    mime_types: Vec<String>,
) {
    state.install_x11_selection(xwm, target, mime_types);
}

pub(super) fn clear(state: &mut State, xwm: XwmId, target: SelectionTarget) {
    state.clear_x11_selection(xwm, target);
}
