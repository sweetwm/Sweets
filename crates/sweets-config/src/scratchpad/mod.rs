pub(crate) mod lua;

use crate::{DirectCommand, RuleMatcher, RulePosition, RuleSize, SpecialName};

/// maximum number of active and retained named tools in one session
pub const MAX_SCRATCHPADS: usize = 16;

/// a validated tool name, independent of the special-workspace namespace
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ScratchpadName(SpecialName);

impl ScratchpadName {
    /// accept a case-sensitive plain identifier of at most 32 bytes
    pub fn parse(name: &str) -> Option<Self> {
        SpecialName::parse(name).map(Self)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl std::fmt::Display for ScratchpadName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// an explicit request for one named floating tool
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScratchpadAction {
    Toggle,
    Show,
    Hide,
    Release,
}

impl ScratchpadAction {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Toggle => "scratchpad_toggle",
            Self::Show => "scratchpad_show",
            Self::Hide => "scratchpad_hide",
            Self::Release => "scratchpad_release",
        }
    }
}

/// one named tool's launch, association, placement and visibility policy
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScratchpadConfig {
    name: ScratchpadName,
    command: DirectCommand,
    matcher: RuleMatcher,
    size: RuleSize,
    position: RulePosition,
    hide_on_focus_loss: bool,
    exclusive: bool,
    sticky: bool,
}

impl ScratchpadConfig {
    pub fn name(&self) -> &ScratchpadName {
        &self.name
    }

    pub fn command(&self) -> &DirectCommand {
        &self.command
    }

    pub fn matcher(&self) -> &RuleMatcher {
        &self.matcher
    }

    pub fn size(&self) -> RuleSize {
        self.size
    }

    pub fn position(&self) -> RulePosition {
        self.position
    }

    pub fn hide_on_focus_loss(&self) -> bool {
        self.hide_on_focus_loss
    }

    /// whether showing this tool displaces the other tools on its monitor
    pub fn exclusive(&self) -> bool {
        self.exclusive
    }

    /// whether the shown tool follows numbered workspace switches on its monitor
    pub fn sticky(&self) -> bool {
        self.sticky
    }
}

#[cfg(test)]
mod tests;
