use std::{collections::VecDeque, os::fd::OwnedFd};

use smithay::{
    input::Seat,
    wayland::selection::{
        SelectionHandler, SelectionSource, SelectionTarget,
        data_device::{
            clear_data_device_selection, current_data_device_selection_userdata,
            set_data_device_selection,
        },
        ext_data_control::{
            DataControlHandler as ExtDataControlHandler, DataControlState as ExtDataControlState,
        },
        primary_selection::{
            PrimarySelectionHandler, PrimarySelectionState, clear_primary_selection,
            current_primary_selection_userdata, set_primary_selection,
        },
        wlr_data_control::{
            DataControlHandler as WlrDataControlHandler, DataControlState as WlrDataControlState,
        },
    },
    xwayland::xwm::XwmId,
};
use tracing::{debug, warn};

use super::State;

const MAX_SELECTION_MIME_TYPES: usize = 64;
const MAX_SELECTION_MIME_LEN: usize = 255;
const MAX_PENDING_X11_TRANSFERS: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct X11SelectionOwner {
    pub(crate) xwm: XwmId,
    pub(crate) target: SelectionTarget,
}

pub(crate) struct PendingX11SelectionTransfer {
    pub(crate) owner: X11SelectionOwner,
    pub(crate) mime_type: String,
    pub(crate) fd: OwnedFd,
}

#[derive(Default)]
pub(crate) struct SelectionBridgeState {
    clipboard_mime_types: Option<Vec<String>>,
    primary_mime_types: Option<Vec<String>>,
    pending_x11_transfers: VecDeque<PendingX11SelectionTransfer>,
}

impl SelectionBridgeState {
    fn wayland_mime_types_mut(&mut self, target: SelectionTarget) -> &mut Option<Vec<String>> {
        match target {
            SelectionTarget::Clipboard => &mut self.clipboard_mime_types,
            SelectionTarget::Primary => &mut self.primary_mime_types,
        }
    }
}

impl State {
    pub(crate) fn primary_selection_bridge_enabled(&self, target: SelectionTarget) -> bool {
        !matches!(target, SelectionTarget::Primary) || self.primary_selection_enabled
    }

    pub(crate) fn replace_primary_selection(&mut self, enabled: bool) {
        if self.primary_selection_enabled == enabled {
            return;
        }
        self.primary_selection_enabled = enabled;
        if !enabled {
            if let Some(xwm) = self.xwm_id() {
                self.clear_x11_selection(xwm, SelectionTarget::Primary);
            }
            self.selection_bridge
                .pending_x11_transfers
                .retain(|transfer| !matches!(transfer.owner.target, SelectionTarget::Primary));
        }
        if let Some(xwm) = self.xwm.as_mut() {
            let mime_types = enabled
                .then(|| self.selection_bridge.primary_mime_types.clone())
                .flatten();
            if let Err(error) = xwm.new_selection(SelectionTarget::Primary, mime_types) {
                warn!(%error, "failed to update XWayland primary-selection bridge");
            }
        }
        debug!(
            enabled,
            "changed primary-selection availability for new clients and XWayland bridge"
        );
    }

    pub(crate) fn install_x11_selection(
        &mut self,
        xwm: XwmId,
        target: SelectionTarget,
        mime_types: Vec<String>,
    ) {
        if !self.primary_selection_bridge_enabled(target) {
            debug!(
                ?target,
                "declined X11 primary selection while the bridge is disabled"
            );
            return;
        }
        let mime_types = bounded_mime_types(mime_types);
        *self.selection_bridge.wayland_mime_types_mut(target) = None;
        if mime_types.is_empty() {
            self.clear_x11_selection(xwm, target);
            return;
        }
        let owner = X11SelectionOwner { xwm, target };
        match target {
            SelectionTarget::Clipboard => {
                set_data_device_selection(&self.display_handle, &self.seat, mime_types, owner)
            }
            SelectionTarget::Primary => {
                set_primary_selection(&self.display_handle, &self.seat, mime_types, owner)
            }
        }
        debug!(
            ?xwm,
            ?target,
            "mirrored X11 selection into the Wayland seat"
        );
    }

    pub(crate) fn clear_x11_selection(&mut self, xwm: XwmId, target: SelectionTarget) {
        if self.x11_selection_owner(target).as_ref() != Some(&X11SelectionOwner { xwm, target }) {
            return;
        }
        match target {
            SelectionTarget::Clipboard => {
                clear_data_device_selection(&self.display_handle, &self.seat)
            }
            SelectionTarget::Primary => clear_primary_selection(&self.display_handle, &self.seat),
        }
        debug!(?xwm, ?target, "cleared disconnected X11 selection owner");
    }

    pub(crate) fn clear_x11_selections(&mut self, xwm: XwmId) {
        self.clear_x11_selection(xwm, SelectionTarget::Clipboard);
        self.clear_x11_selection(xwm, SelectionTarget::Primary);
        self.selection_bridge
            .pending_x11_transfers
            .retain(|transfer| transfer.owner.xwm != xwm);
    }

    pub(crate) fn replay_wayland_selections_to_xwm(&mut self) {
        let selections = [
            (
                SelectionTarget::Clipboard,
                self.selection_bridge.clipboard_mime_types.clone(),
            ),
            (
                SelectionTarget::Primary,
                self.selection_bridge.primary_mime_types.clone(),
            ),
        ];
        let Some(xwm) = self.xwm.as_mut() else { return };
        for (target, mime_types) in selections {
            if matches!(target, SelectionTarget::Primary) && !self.primary_selection_enabled {
                continue;
            }
            if let Err(error) = xwm.new_selection(target, mime_types) {
                warn!(%error, ?target, "failed to replay Wayland selection to XWayland");
            }
        }
    }

    pub(crate) fn take_pending_x11_selection_transfers(
        &mut self,
    ) -> VecDeque<PendingX11SelectionTransfer> {
        std::mem::take(&mut self.selection_bridge.pending_x11_transfers)
    }

    pub(crate) fn x11_selection_access_allowed(&self, xwm: XwmId, target: SelectionTarget) -> bool {
        self.primary_selection_bridge_enabled(target)
            && !self.is_session_locked()
            && !self.input_method_is_suspended()
            && self
                .keyboard
                .current_focus()
                .filter(smithay::utils::IsAlive::alive)
                .and_then(|focus| focus.xwm_id())
                == Some(xwm)
    }

    fn x11_selection_owner(&self, target: SelectionTarget) -> Option<X11SelectionOwner> {
        match target {
            SelectionTarget::Clipboard => current_data_device_selection_userdata(&self.seat),
            SelectionTarget::Primary => current_primary_selection_userdata(&self.seat),
        }
        .map(|owner| owner.clone())
    }
}

impl SelectionHandler for State {
    type SelectionUserData = X11SelectionOwner;

    fn new_selection(
        &mut self,
        target: SelectionTarget,
        source: Option<SelectionSource>,
        _seat: Seat<Self>,
    ) {
        let mime_types = source.map(|source| bounded_mime_types(source.mime_types()));
        self.selection_bridge
            .wayland_mime_types_mut(target)
            .clone_from(&mime_types);
        if !self.primary_selection_bridge_enabled(target) {
            debug!(
                ?target,
                "declined Wayland primary selection for XWayland while the bridge is disabled"
            );
            return;
        }
        let Some(xwm) = self.xwm.as_mut() else { return };
        if let Err(error) = xwm.new_selection(target, mime_types) {
            warn!(%error, ?target, "failed to mirror Wayland selection into XWayland");
        }
    }

    fn send_selection(
        &mut self,
        target: SelectionTarget,
        mime_type: String,
        fd: OwnedFd,
        _seat: Seat<Self>,
        owner: &Self::SelectionUserData,
    ) {
        if owner.target != target || bounded_mime_type(&mime_type).is_none() {
            warn!(?target, "rejected invalid X11 selection transfer request");
            return;
        }
        if self.selection_bridge.pending_x11_transfers.len() >= MAX_PENDING_X11_TRANSFERS {
            warn!(?target, "rejected X11 selection transfer at queue limit");
            return;
        }
        self.selection_bridge
            .pending_x11_transfers
            .push_back(PendingX11SelectionTransfer {
                owner: owner.clone(),
                mime_type,
                fd,
            });
    }
}

pub(crate) fn bounded_mime_types(mime_types: Vec<String>) -> Vec<String> {
    let mut bounded = Vec::with_capacity(mime_types.len().min(MAX_SELECTION_MIME_TYPES));
    for mime_type in mime_types {
        if bounded.len() == MAX_SELECTION_MIME_TYPES {
            break;
        }
        if let Some(mime_type) = bounded_mime_type(&mime_type)
            && !bounded.contains(&mime_type)
        {
            bounded.push(mime_type);
        }
    }
    bounded
}

fn bounded_mime_type(mime_type: &str) -> Option<String> {
    (!mime_type.is_empty()
        && mime_type.len() <= MAX_SELECTION_MIME_LEN
        && !mime_type.as_bytes().contains(&0))
    .then(|| mime_type.to_owned())
}

impl PrimarySelectionHandler for State {
    fn primary_selection_state(&mut self) -> &mut PrimarySelectionState {
        &mut self.primary_selection
    }
}

impl WlrDataControlHandler for State {
    fn data_control_state(&mut self) -> &mut WlrDataControlState {
        &mut self.wlr_data_control
    }
}

impl ExtDataControlHandler for State {
    fn data_control_state(&mut self) -> &mut ExtDataControlState {
        &mut self.ext_data_control
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_SELECTION_MIME_TYPES, bounded_mime_types};

    #[test]
    fn selection_mime_types_are_bounded_and_deduplicated() {
        let mut input = vec![String::new(), "text/plain".into(), "text/plain".into()];
        input.extend((0..100).map(|index| format!("application/x-sweets-{index}")));
        input.push("x".repeat(256));
        let output = bounded_mime_types(input);
        assert_eq!(output[0], "text/plain");
        assert_eq!(output.len(), MAX_SELECTION_MIME_TYPES);
        assert_eq!(
            output.iter().filter(|mime| *mime == "text/plain").count(),
            1
        );
        assert!(output.iter().all(|mime| mime.len() <= 255));
    }
}
