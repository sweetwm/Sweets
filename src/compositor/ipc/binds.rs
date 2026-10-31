use sweets_config::{Binding, BindingModeSet};
use sweets_ipc::{
    BindingEdge, BindingSnapshot, BindsQuery, BindsSnapshot, ErrorCode, IpcError,
    MAX_BINDING_ARGUMENT_BYTES, MAX_BINDING_DESCRIPTION_BYTES, MAX_BINDING_MODES,
    MAX_BINDING_TRIGGER_BYTES, MAX_BINDINGS,
};

use super::{bounded_count, clipped};
use crate::protocol::State;

impl State {
    pub(super) fn ipc_binds(&self, query: BindsQuery) -> Result<BindsSnapshot, IpcError> {
        let config = self.active_config.current();
        let index = match query.mode.as_deref() {
            None => self.active_binding_mode_index(),
            Some(name) => {
                if name.is_empty() || name.len() > sweets_ipc::MAX_STRING_BYTES {
                    return Err(IpcError::new(
                        ErrorCode::InvalidRequest,
                        "binding mode name is empty or exceeds the string limit",
                    ));
                }
                config.binding_mode_index(name).ok_or_else(|| {
                    IpcError::new(ErrorCode::NotFound, "binding mode was not found")
                })?
            }
        };
        let modes = config.binding_modes();
        let bindings = config.binding_set(index);
        bounded_count(modes.len(), MAX_BINDING_MODES, "binding mode")?;
        bounded_count(bindings.len(), MAX_BINDINGS, "binding")?;
        let mode_name = |mode: &BindingModeSet| mode.name().as_str().to_owned();
        Ok(BindsSnapshot {
            mode: index
                .named_position()
                .and_then(|position| modes.get(position))
                .map(mode_name),
            active_mode: self.binding_mode().map(str::to_owned),
            modes: modes.iter().map(mode_name).collect(),
            bindings: bindings
                .iter()
                .map(|binding| binding_snapshot(binding, modes))
                .collect(),
        })
    }
}

fn binding_snapshot(binding: &Binding, modes: &[BindingModeSet]) -> BindingSnapshot {
    let action = binding.action();
    BindingSnapshot {
        context: match binding.context() {
            sweets_config::BindingContext::All => sweets_ipc::BindingContext::All,
            sweets_config::BindingContext::Desktop => sweets_ipc::BindingContext::Desktop,
        },
        trigger: clipped(&binding.trigger_text(), MAX_BINDING_TRIGGER_BYTES),
        action: action.name().to_owned(),
        argument: action
            .argument_text(modes)
            .map(|argument| clipped(&argument, MAX_BINDING_ARGUMENT_BYTES)),
        description: binding
            .description()
            .map(|description| clipped(description.as_str(), MAX_BINDING_DESCRIPTION_BYTES)),
        allow_when_locked: binding.allows_when_locked(),
        allow_inhibiting: binding.allows_inhibiting(),
        allow_extra_modifiers: binding.allows_extra_modifiers(),
        layout_dependent: binding.layout_dependent(),
        all_modes: binding.applies_in_all_modes(),
        repeating: binding.repeats(),
        on: if binding.on_release() {
            BindingEdge::Release
        } else {
            BindingEdge::Press
        },
        cooldown_ms: u16::try_from(binding.cooldown().interval().as_millis()).unwrap_or(u16::MAX),
    }
}
