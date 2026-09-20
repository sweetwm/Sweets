use sweets_config::InputSelector;

/// toggle_input selectors whose override is live, matching the rule limit
const OVERRIDE_LIMIT: usize = 64;

/// selectors a toggle_input binding has forced on or off, applied after the
/// configuration in declaration order the way input rules are
#[derive(Debug, Default)]
pub(in crate::backend::native) struct InputOverrides(Vec<(InputSelector, bool)>);

impl InputOverrides {
    /// what the overrides force on one device, if any
    pub(in crate::backend::native) fn resolve(&self, name: &str, touchpad: bool) -> Option<bool> {
        self.0
            .iter()
            .filter(|(selector, _)| selector.matches(name, true, touchpad))
            .map(|(_, enabled)| *enabled)
            .next_back()
    }

    pub(super) fn take(&mut self, selector: &InputSelector) -> Option<bool> {
        let position = self.0.iter().position(|(held, _)| held == selector)?;
        Some(self.0.remove(position).1)
    }

    pub(super) fn push(&mut self, selector: &InputSelector, enabled: bool) -> bool {
        if self.0.len() == OVERRIDE_LIMIT {
            return false;
        }
        self.0.push((selector.clone(), enabled));
        true
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}
