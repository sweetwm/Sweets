pub(crate) mod lua;

use std::sync::Arc;

use crate::DirectCommand;

const SWITCH_BINDING_LIMIT: usize = 64;

/// hardware-switch transition accepted by a configured switch binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SwitchTrigger {
    LidClosed,
    LidOpen,
    TabletModeOn,
    TabletModeOff,
}

impl SwitchTrigger {
    pub(crate) fn parse(selector: &str) -> Option<Self> {
        if selector.eq_ignore_ascii_case("lid:closed") {
            Some(Self::LidClosed)
        } else if selector.eq_ignore_ascii_case("lid:open") {
            Some(Self::LidOpen)
        } else if selector.eq_ignore_ascii_case("tablet_mode:on") {
            Some(Self::TabletModeOn)
        } else if selector.eq_ignore_ascii_case("tablet_mode:off") {
            Some(Self::TabletModeOff)
        } else {
            None
        }
    }
}

/// one validated hardware-switch trigger and direct process command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SwitchBinding {
    trigger: SwitchTrigger,
    command: DirectCommand,
}

impl SwitchBinding {
    pub(crate) fn new(trigger: SwitchTrigger, command: DirectCommand) -> Self {
        Self { trigger, command }
    }

    /// hardware transition matched by this binding.
    pub fn trigger(&self) -> SwitchTrigger {
        self.trigger
    }

    /// direct argv command launched for a matching transition.
    pub fn command(&self) -> &DirectCommand {
        &self.command
    }
}

#[derive(Default)]
pub(crate) struct SwitchBindingBuilder {
    bindings: Vec<SwitchBinding>,
}

impl SwitchBindingBuilder {
    pub(crate) fn push(&mut self, binding: SwitchBinding) -> Result<(), String> {
        if self.bindings.len() == SWITCH_BINDING_LIMIT {
            return Err(format!(
                "switch binding count exceeds {SWITCH_BINDING_LIMIT}"
            ));
        }
        self.bindings.push(binding);
        Ok(())
    }

    pub(crate) fn finish(self) -> Arc<[SwitchBinding]> {
        self.bindings.into()
    }
}
