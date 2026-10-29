use sweets_ipc::{CycleDirection, ErrorCode, IpcError, KeyboardLayoutTarget};

use super::State;

impl State {
    pub(super) fn ipc_set_keyboard_layout(
        &mut self,
        target: KeyboardLayoutTarget,
    ) -> Result<bool, IpcError> {
        let target = match target {
            KeyboardLayoutTarget::Cycle(direction) => {
                sweets_config::KeyboardLayoutTarget::Cycle(match direction {
                    CycleDirection::Next => sweets_config::CycleDirection::Next,
                    CycleDirection::Previous => sweets_config::CycleDirection::Previous,
                })
            }
            KeyboardLayoutTarget::Index(index) => {
                let Some(index) = index.checked_add(1).and_then(|i| u8::try_from(i).ok()) else {
                    tracing::debug!(index, "keyboard layout refused: index is out of range");
                    return Err(IpcError::new(
                        ErrorCode::InvalidRequest,
                        "keyboard layout index is out of range",
                    ));
                };
                sweets_config::KeyboardLayoutTarget::Index(index)
            }
        };
        self.set_keyboard_layout(target).map_err(|_| {
            IpcError::new(
                ErrorCode::InvalidRequest,
                "keyboard layout index does not name a compiled seat layout",
            )
        })
    }
}
