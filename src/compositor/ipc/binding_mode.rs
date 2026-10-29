use sweets_ipc::{ErrorCode, IpcError, MAX_STRING_BYTES};

use super::State;
use crate::protocol::binding_mode::BindingModeReset;

impl State {
    pub(super) fn ipc_set_binding_mode(&mut self, name: &str) -> Result<bool, IpcError> {
        if name.is_empty() || name.len() > MAX_STRING_BYTES {
            tracing::debug!("binding mode refused: name is empty or too long");
            return Err(IpcError::new(
                ErrorCode::InvalidRequest,
                "binding mode name must contain 1 to 512 bytes",
            ));
        }
        let index = self
            .active_config
            .current()
            .binding_mode_index(name)
            .ok_or_else(|| {
                tracing::debug!(name, "binding mode refused: name was not found");
                IpcError::new(ErrorCode::NotFound, "binding mode name was not found")
            })?;
        Ok(if index.is_default() {
            self.reset_binding_mode(BindingModeReset::Control)
        } else {
            self.set_binding_mode(index)
        })
    }
}
