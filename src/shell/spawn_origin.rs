use smithay::reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface};
use tracing::debug;

use super::{OpeningDecision, ShellState};
use crate::desktop::{OriginPlacement, ViewId, WorkspaceRef};

/// what a spawn origin did to the window that redeemed it
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SpawnPlacement {
    Moved,
    AlreadyThere,
    RuleWins,
    Transient,
    Stale,
    Deferred,
}

impl SpawnPlacement {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Moved => "moved",
            Self::AlreadyThere => "already-there",
            Self::RuleWins => "rule-wins",
            Self::Transient => "transient",
            Self::Stale => "stale",
            Self::Deferred => "deferred",
        }
    }
}

impl ShellState {
    /// the workspace a spawn binding records as its origin
    pub(crate) fn spawn_origin_workspace(&self) -> WorkspaceRef {
        self.desktop.spawn_origin_workspace()
    }

    /// redeem origin and explicit opening values for a never-mapped XDG window
    pub(crate) fn claim_spawn_origin(
        &mut self,
        surface: &WlSurface,
        origin: Option<WorkspaceRef>,
        launch: Option<sweets_config::LaunchOverride>,
        pointer: Option<(f64, f64)>,
    ) -> Option<SpawnPlacement> {
        let index = self
            .views
            .iter()
            .position(|view| view.root_surface() == surface)?;
        if self.views[index].has_mapped() {
            debug!(view = ?self.views[index].id(), "refused launch placement for a previously mapped view");
            return None;
        }
        if self.views[index].pending_launch.is_some()
            || self.views[index]
                .opening_decision()
                .is_some_and(|decision| decision.launch.is_some())
        {
            debug!(view = ?self.views[index].id(), "refused a second launch contribution");
            return Some(SpawnPlacement::AlreadyThere);
        }
        self.views[index].spawn_origin = origin;
        let placement = self.apply_held_spawn_origin(index, pointer);
        if let Some(launch) = launch {
            self.views[index].pending_launch = Some(launch);
            self.apply_held_launch(index, pointer);
        }
        if placement == SpawnPlacement::Moved || launch.is_some() {
            self.sync_toplevel_configure(self.views[index].id());
        }
        debug!(
            view = ?self.views[index].id(),
            surface = ?surface.id(),
            ?origin,
            placement = placement.as_str(),
            "redeemed a spawn activation token"
        );
        Some(placement)
    }

    fn apply_held_launch(&mut self, index: usize, pointer: Option<(f64, f64)>) {
        if self.views[index].opening_decision().is_none() {
            return;
        }
        let Some(launch) = self.views[index].pending_launch.take() else {
            return;
        };
        let id = self.views[index].id();
        let Some(decision) = self.views[index].opening_decision_mut() else {
            return;
        };
        decision.launch = Some(launch);
        let policy = decision.effective_policy();
        decision.geometry_restored &= policy.floating() != Some(false)
            && policy.size().is_none()
            && policy.position().is_none();
        decision.workspace_floating_default = None;
        let deferred = self.desktop.apply_opening_geometry(id, &policy, pointer);
        let Some(decision) = self.views[index].opening_decision() else {
            return;
        };
        let group = self.resolve_tab_opening(id, decision);
        if let Some(decision) = self.views[index].opening_decision_mut() {
            decision.group_target = group;
        }
        debug!(
            ?id,
            ?launch,
            ?policy,
            deferred,
            target = ?self.desktop.initial_content_target(id),
            "retained launch opening contribution"
        );
    }

    /// applies an origin held from before the opening rules resolved
    pub(super) fn apply_held_spawn_origin(
        &mut self,
        index: usize,
        pointer: Option<(f64, f64)>,
    ) -> SpawnPlacement {
        let view = &self.views[index];
        let id = view.id();
        let Some(decision) = view.opening_decision() else {
            return SpawnPlacement::Deferred;
        };
        let Some(origin) = view.spawn_origin else {
            return SpawnPlacement::AlreadyThere;
        };
        let refusal = spawn_origin_refusal(decision);
        let position = decision.effective_policy().position();
        let previous_floating_default = decision.workspace_floating_default;
        let floating_defaults = decision.workspace_floating_defaults;
        self.views[index].spawn_origin = None;
        let placement = refusal.unwrap_or_else(|| self.place_at_spawn_origin(id, origin));
        if placement == SpawnPlacement::Moved {
            if let Some(decision) = self.views[index].opening_decision()
                && decision.launch.is_some()
            {
                self.desktop
                    .apply_opening_geometry(id, &decision.effective_policy(), pointer);
            }
            // the move dropped the floating rectangle, so look again on the new output
            let restored = self.views[index]
                .opening_decision()
                .and_then(|decision| self.remembered_rect(id, decision))
                .is_some_and(|rect| self.desktop.restore_floating_geometry(id, rect));
            let Some(decision) = self.views[index].opening_decision_mut() else {
                return placement;
            };
            decision.geometry_restored |= restored;
            let explicit_floating = decision.explicit_floating();
            let source = self.desktop.reconcile_workspace_opening_floating(
                id,
                previous_floating_default,
                explicit_floating,
                &floating_defaults,
            );
            if let Some(decision) = self.views[index].opening_decision_mut() {
                decision.workspace_floating_default = source;
            }
            if let Some(reason) = self
                .desktop
                .apply_size_hint_opening_policy(id, explicit_floating)
            {
                self.views[index].set_size_hint_floating_reason(reason);
            }
            self.desktop
                .refresh_pointer_opening_position(id, position, pointer);
            if self.views[index]
                .opening_decision()
                .is_some_and(|decision| decision.allows_cascade())
            {
                self.desktop.place_opening_floating(id);
            }
        }
        placement
    }

    fn place_at_spawn_origin(&mut self, id: ViewId, origin: WorkspaceRef) -> SpawnPlacement {
        match self.desktop.place_unmapped_at_origin(id, origin) {
            Some(OriginPlacement::Moved) => SpawnPlacement::Moved,
            Some(OriginPlacement::AlreadyThere) | None => SpawnPlacement::AlreadyThere,
            Some(OriginPlacement::Stale) => SpawnPlacement::Stale,
        }
    }
}

/// a rule is a statement by the user and a token only an inference, rule
/// placement wins and a transient stays with its parent
fn spawn_origin_refusal(decision: &OpeningDecision) -> Option<SpawnPlacement> {
    if decision.places_window() {
        Some(SpawnPlacement::RuleWins)
    } else if decision.identity().is_transient() {
        Some(SpawnPlacement::Transient)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sweets_config::{ViewIdentity, load_source};

    use super::{SpawnPlacement, spawn_origin_refusal};
    use crate::shell::OpeningDecision;

    fn refusal(rule: &str, transient: bool) -> Option<SpawnPlacement> {
        let config = load_source(Path::new("/test/spawn.lua"), rule.as_bytes())
            .unwrap_or_else(|error| panic!("rule should load: {error}"));
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, transient);
        let (decision, error) = OpeningDecision::resolve(0, config.window_rules().into(), identity);
        assert!(error.is_none());
        spawn_origin_refusal(&decision)
    }

    #[test]
    fn a_rule_placement_and_a_parent_both_beat_the_token() {
        for rule in [
            r#"sweets.window_rule({ app_id = "app", workspace = 4 })"#,
            r#"sweets.window_rule({ app_id = "app", monitor = "HL-2" })"#,
            r#"sweets.window_rule({ app_id = "app", special = "notes" })"#,
            r#"sweets.window_rule({ app_id = "app", pin = true })"#,
        ] {
            assert_eq!(
                refusal(rule, false),
                Some(SpawnPlacement::RuleWins),
                "{rule}"
            );
        }
        assert_eq!(refusal("", true), Some(SpawnPlacement::Transient));
        // a rule that decides something other than placement leaves it to the token
        let styling = r#"sweets.window_rule({ app_id = "app", opacity = 0.9, floating = true })"#;
        assert_eq!(refusal(styling, false), None);
        assert_eq!(refusal("", false), None);
    }
}
