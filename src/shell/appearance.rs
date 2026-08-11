use std::sync::Arc;

use sweets_config::{AppearanceRule, ViewAppearance, ViewIdentity, resolve_view_appearance};
use tracing::debug;

use super::ShellState;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct AppearanceRuleSet {
    generation: u64,
    rules: Arc<[AppearanceRule]>,
}

impl AppearanceRuleSet {
    pub(super) fn new(generation: u64, rules: &[AppearanceRule]) -> Self {
        Self {
            generation,
            rules: rules.into(),
        }
    }

    pub(super) fn resolve(&self, identity: &ViewIdentity) -> AppearanceDecision {
        AppearanceDecision {
            generation: self.generation,
            appearance: resolve_view_appearance(&self.rules, identity),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct AppearanceDecision {
    generation: u64,
    appearance: ViewAppearance,
}

impl AppearanceDecision {
    pub(super) fn opacity(self) -> f32 {
        self.appearance.opacity().value()
    }

    fn same_effective_appearance(self, other: Self) -> bool {
        self.appearance == other.appearance
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct AppearanceUpdate {
    pub(crate) effective_changed: bool,
    pub(crate) visible_changed: bool,
}

impl ShellState {
    pub(crate) fn replace_appearance_rules(
        &mut self,
        generation: u64,
        rules: &[AppearanceRule],
    ) -> AppearanceUpdate {
        let next = AppearanceRuleSet::new(generation, rules);
        let resolved = self
            .views
            .iter()
            .enumerate()
            .filter_map(|(index, view)| {
                let identity = view.opening_decision()?.identity();
                Some((index, next.resolve(identity)))
            })
            .collect::<Vec<_>>();

        let mut update = AppearanceUpdate::default();
        for (index, decision) in &resolved {
            if self.views[*index]
                .appearance_decision()
                .same_effective_appearance(*decision)
            {
                continue;
            }
            update.effective_changed = true;
            update.visible_changed |= self.presented_target(self.views[*index].id()).is_some();
        }

        self.appearance_rules = next;
        for (index, decision) in resolved {
            let view = &mut self.views[index];
            if !view
                .appearance_decision()
                .same_effective_appearance(decision)
            {
                debug!(
                    view = ?view.id(),
                    appearance_generation = decision.generation,
                    opacity = decision.opacity(),
                    "updated live view appearance"
                );
            }
            view.set_appearance_decision(decision);
        }
        update
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sweets_config::{ViewIdentity, load_source};

    use super::AppearanceRuleSet;

    #[test]
    fn replacement_generation_does_not_change_an_equal_effective_value() {
        let first = load_source(
            Path::new("/test/first.lua"),
            br#"sweets.appearance_rule({ app_id = "foot", opacity = 0.75 })"#,
        )
        .expect("first appearance config should load");
        let second = load_source(
            Path::new("/test/second.lua"),
            br#"
                sweets.appearance_rule({ backend = "xdg", opacity = 0.5 })
                sweets.appearance_rule({ app_id = "foot", opacity = 0.75 })
            "#,
        )
        .expect("second appearance config should load");
        let identity = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);

        let first = AppearanceRuleSet::new(3, first.appearance_rules()).resolve(&identity);
        let second = AppearanceRuleSet::new(4, second.appearance_rules()).resolve(&identity);
        assert_eq!(first.opacity(), 0.75);
        assert_eq!(second.opacity(), 0.75);
        assert!(first.same_effective_appearance(second));
        assert_ne!(
            first, second,
            "the accepted generation remains observable internally"
        );
    }
}
