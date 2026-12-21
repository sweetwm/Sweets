use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface, wayland::compositor::get_parent,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use sweets_config::{
    OnActivate, OpeningPolicy, RuleResolutionError, ViewIdentity, WindowGroupRule, WindowRule,
    resolve_opening_policy,
};
use tracing::{debug, warn};

use super::ShellState;
use crate::desktop::{OpeningGroup, WorkspaceFloatingDefaults, WorkspaceId};

#[derive(Clone, Debug)]
pub(crate) struct OpeningRuleSnapshot {
    pub(crate) tearing: Option<bool>,
    pub(crate) id: crate::desktop::ViewId,
    pub(crate) generation: u64,
    pub(crate) identity: ViewIdentity,
    pub(crate) policy: OpeningPolicy,
    /// the rule set that resolved this decision, retained so a diagnostic
    /// reports the rules the view actually saw rather than the live set
    pub(crate) rules: Arc<[WindowRule]>,
    pub(crate) resolution_error: Option<RuleResolutionError>,
    pub(crate) monitor_missing: bool,
    pub(crate) geometry_deferred: bool,
    pub(crate) workspace_floating_default: Option<u8>,
    pub(crate) group_enabled: bool,
    pub(crate) group_after: Option<crate::desktop::ViewId>,
}

/// how long after compositor start a view still counts as a startup window
const STARTUP_WINDOW: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct OpeningRuleSet {
    generation: u64,
    rules: Arc<[WindowRule]>,
    /// measured from compositor start, so a reload can never extend it
    started: Instant,
}

impl OpeningRuleSet {
    pub(super) fn new(generation: u64, rules: &[WindowRule]) -> Self {
        Self {
            generation,
            rules: rules.into(),
            started: Instant::now(),
        }
    }

    /// adopts a reloaded rule set while retaining the startup instant
    pub(super) fn replace(&mut self, generation: u64, rules: &[WindowRule]) {
        self.generation = generation;
        self.rules = rules.into();
    }

    #[cfg(test)]
    fn started_at(mut self, started: Instant) -> Self {
        self.started = started;
        self
    }

    pub(super) fn resolve(
        &self,
        identity: ViewIdentity,
    ) -> (OpeningDecision, Option<RuleResolutionError>) {
        let identity = identity.with_at_startup(self.started.elapsed() < STARTUP_WINDOW);
        OpeningDecision::resolve(self.generation, Arc::clone(&self.rules), identity)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct OpeningDecision {
    generation: u64,
    identity: ViewIdentity,
    policy: OpeningPolicy,
    pub(super) launch: Option<sweets_config::LaunchOverride>,
    pub(super) launch_workspace: Option<WorkspaceId>,
    rules: Arc<[WindowRule]>,
    allow_transient_reassignment: bool,
    resolution_error: Option<RuleResolutionError>,
    monitor_missing: bool,
    geometry_deferred: bool,
    /// a remembered rectangle floated this window, which counts as explicit
    pub(super) geometry_restored: bool,
    pub(super) workspace_floating_default: Option<u8>,
    group_policy: WindowGroupRule,
    group_position: sweets_config::NewTabPosition,
    pub(super) group_target: Option<crate::desktop::OpeningGroup>,
    pub(super) workspace_floating_defaults: WorkspaceFloatingDefaults,
}

/// a runtime state transition requested by the window itself
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ClientStateRequest {
    Maximize,
    Minimize,
    Fullscreen,
    Stacking,
}

impl ClientStateRequest {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Maximize => "maximize",
            Self::Minimize => "minimize",
            Self::Fullscreen => "fullscreen",
            Self::Stacking => "stacking",
        }
    }
}

impl OpeningDecision {
    pub(super) fn allows_cascade(&self) -> bool {
        !self.identity.is_dialog()
            && !self.identity.is_transient()
            && self.effective_policy().position().is_none()
            && !self.geometry_restored
    }

    pub(super) fn resolve(
        generation: u64,
        rules: Arc<[WindowRule]>,
        identity: ViewIdentity,
    ) -> (Self, Option<RuleResolutionError>) {
        let allow_transient_reassignment = rules
            .iter()
            .rev()
            .find(|rule| {
                rule.matcher().matches(&identity)
                    && (rule.policy().workspace().is_some()
                        || !rule.policy().monitors().is_empty()
                        || rule.policy().special().is_some())
            })
            .is_some_and(|rule| {
                rule.matcher().require().dialog().is_some()
                    || rule.matcher().require().transient().is_some()
            });
        match resolve_opening_policy(&rules, &identity) {
            Ok(policy) => (
                Self {
                    generation,
                    identity,
                    policy,
                    launch: None,
                    launch_workspace: None,
                    rules,
                    allow_transient_reassignment,
                    resolution_error: None,
                    monitor_missing: false,
                    geometry_deferred: false,
                    geometry_restored: false,
                    workspace_floating_default: None,
                    group_policy: WindowGroupRule::Never,
                    group_position: Default::default(),
                    group_target: None,
                    workspace_floating_defaults: WorkspaceFloatingDefaults::default(),
                },
                None,
            ),
            Err(error) => (
                Self {
                    generation,
                    identity,
                    policy: OpeningPolicy::default(),
                    launch: None,
                    launch_workspace: None,
                    rules,
                    allow_transient_reassignment,
                    resolution_error: Some(error),
                    monitor_missing: false,
                    geometry_deferred: false,
                    geometry_restored: false,
                    workspace_floating_default: None,
                    group_policy: WindowGroupRule::Never,
                    group_position: Default::default(),
                    group_target: None,
                    workspace_floating_defaults: WorkspaceFloatingDefaults::default(),
                },
                Some(error),
            ),
        }
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn identity(&self) -> &ViewIdentity {
        &self.identity
    }

    /// the rule set this decision was resolved from
    pub(super) fn rules(&self) -> &Arc<[WindowRule]> {
        &self.rules
    }

    pub(super) fn policy(&self) -> &OpeningPolicy {
        &self.policy
    }

    pub(super) fn effective_policy(&self) -> OpeningPolicy {
        self.launch
            .map_or_else(|| self.policy.clone(), |launch| launch.apply(&self.policy))
    }

    /// effective floating choice, including restored geometry
    pub(super) fn explicit_floating(&self) -> Option<bool> {
        self.effective_policy()
            .floating()
            .or(self.geometry_restored.then_some(true))
    }

    pub(super) fn resolution_error(&self) -> Option<RuleResolutionError> {
        self.resolution_error
    }

    pub(super) fn monitor_missing(&self) -> bool {
        self.monitor_missing
    }

    pub(super) fn geometry_deferred(&self) -> bool {
        self.geometry_deferred
    }

    /// whether the opening has an explicit destination
    pub(super) fn places_window(&self) -> bool {
        self.launch_workspace.is_some()
            || self.policy.workspace().is_some()
            || !self.policy.monitors().is_empty()
            || self.policy.special().is_some()
            || self.policy.pinned() == Some(true)
    }

    fn allows_workspace_reassignment(&self) -> bool {
        !self.identity.is_transient() || self.allow_transient_reassignment
    }
}

impl ShellState {
    pub(crate) fn toggle_open_as_floating(&mut self) {
        self.desktop.toggle_open_as_floating();
    }

    pub(crate) fn replace_opening_rules(&mut self, generation: u64, rules: &[WindowRule]) {
        self.opening_rules.replace(generation, rules);
    }

    pub(crate) fn opening_rule_snapshot(
        &self,
        number: u64,
        current_rules: &[WindowRule],
    ) -> Option<OpeningRuleSnapshot> {
        let view = self
            .views
            .iter()
            .find(|view| view.id().number() == number && self.desktop.is_mapped(view.id()))?;
        let decision = view.opening_decision()?;
        Some(OpeningRuleSnapshot {
            tearing: view.tearing_rule(current_rules),
            id: view.id(),
            generation: decision.generation(),
            identity: decision.identity().clone(),
            policy: decision.policy().clone(),
            rules: Arc::clone(decision.rules()),
            resolution_error: decision.resolution_error(),
            monitor_missing: decision.monitor_missing(),
            geometry_deferred: decision.geometry_deferred(),
            workspace_floating_default: decision.workspace_floating_default,
            group_enabled: decision.group_policy != WindowGroupRule::Never,
            group_after: decision.group_target.and_then(OpeningGroup::anchor),
        })
    }

    /// retained scroll policy for a pointer recipient, including its popups
    pub(crate) fn scroll_factors_for_surface(
        &self,
        surface: &WlSurface,
    ) -> crate::input::WindowScrollFactors {
        self.opening_policy_for_surface(surface)
            .map(crate::input::WindowScrollFactors::from_policy)
            .unwrap_or_default()
    }

    pub(crate) fn pinch_factor_for_surface(
        &self,
        surface: &WlSurface,
    ) -> sweets_config::PinchFactor {
        self.opening_policy_for_surface(surface)
            .and_then(OpeningPolicy::pinch_factor)
            .unwrap_or(sweets_config::PinchFactor::DEFAULT)
    }

    fn opening_policy_for_surface(&self, surface: &WlSurface) -> Option<&OpeningPolicy> {
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        let view_id = self
            .views
            .iter()
            .find(|view| view.root_surface() == &root)
            .map(|view| view.id())
            .or_else(|| self.popup_root_view(&root));
        view_id
            .and_then(|id| self.views.iter().find(|view| view.id() == id))
            .and_then(|view| view.opening_decision())
            .map(|decision| decision.policy())
    }

    /// retained hover policy for the owning root supplied by hit testing
    pub(crate) fn focus_on_hover_allowed(&self, root: &WlSurface) -> bool {
        self.views
            .iter()
            .find(|view| view.root_surface() == root)
            .and_then(|view| view.opening_decision())
            .and_then(|decision| decision.policy().focus_on_hover())
            != Some(false)
    }

    /// retained xdg-activation policy for the managed view owning surface
    pub(crate) fn activation_policy(&self, surface: &WlSurface) -> Option<OnActivate> {
        self.view_activation_policy(|view| view.root_surface() == surface)
    }

    /// retained xdg-activation policy for the managed view owning an X11 window
    pub(crate) fn x11_activation_policy(&self, window: u32) -> Option<OnActivate> {
        self.view_activation_policy(|view| view.x11_window_id() == Some(window))
            .or_else(|| {
                self.pending_x11_opening_policy(window)
                    .and_then(|policy| policy.on_activate())
            })
    }

    pub(in crate::shell) fn view_animation_spec(
        &self,
        id: crate::desktop::ViewId,
        family: sweets_config::WindowAnimationFamily,
        global: sweets_config::WindowAnimationSpec,
    ) -> Option<(sweets_config::WindowAnimationSpec, bool)> {
        if !global.enabled() {
            return None;
        }
        let rule = self
            .views
            .iter()
            .find(|view| view.id() == id)
            .and_then(|view| view.opening_decision())
            .map(|decision| decision.policy().animation_rule())
            .unwrap_or_default();
        let (spec, from_rule) = rule.resolve(family, global)?;
        (!spec.duration().is_zero()).then_some((spec, from_rule))
    }

    pub(crate) fn shortcuts_inhibit_allowed(&self, surface: &WlSurface) -> bool {
        self.views
            .iter()
            .find(|view| view.root_surface() == surface)
            .and_then(|view| view.opening_decision())
            .and_then(|decision| decision.policy().shortcuts_inhibit())
            != Some(false)
    }

    /// retained opening policy for one managed Wayland root; unresolved
    /// pre-map requests remain part of the client's initial state
    pub(crate) fn client_state_request_allowed(
        &self,
        surface: &WlSurface,
        request: ClientStateRequest,
    ) -> bool {
        let policy = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .and_then(|view| view.opening_decision())
            .map(OpeningDecision::policy);
        client_state_request_allowed(policy, request)
    }

    /// the same retained policy for one managed X11 window
    pub(crate) fn x11_client_state_request_allowed(
        &self,
        window: u32,
        request: ClientStateRequest,
    ) -> bool {
        let policy = self
            .views
            .iter()
            .find(|view| view.x11_window_id() == Some(window))
            .and_then(|view| view.opening_decision())
            .map(OpeningDecision::policy)
            .or_else(|| self.pending_x11_opening_policy(window));
        client_state_request_allowed(policy, request)
    }

    fn view_activation_policy(
        &self,
        matches: impl Fn(&crate::shell::view::View) -> bool,
    ) -> Option<OnActivate> {
        self.views
            .iter()
            .find(|view| matches(view))
            .and_then(|view| view.opening_decision())
            .and_then(|decision| decision.policy().on_activate())
    }

    pub(super) fn resolve_tab_opening(
        &self,
        id: crate::desktop::ViewId,
        decision: &OpeningDecision,
    ) -> Option<OpeningGroup> {
        let (target, reason) = if decision.group_policy == WindowGroupRule::Never {
            (None, "policy disabled")
        } else if decision.identity().is_dialog() || decision.identity().is_transient() {
            (None, "dialog or transient")
        } else if self.desktop.is_floating(id) {
            (None, "floating opening")
        } else if decision.group_policy == WindowGroupRule::New {
            if self.desktop.can_open_new_group(id) {
                (Some(OpeningGroup::New), "new group")
            } else {
                (None, "no fresh group or non-tiled opening")
            }
        } else if decision.places_window() {
            (None, "explicit placement")
        } else if let Some(join) = self
            .desktop
            .resolve_opening_group(id, decision.group_position)
        {
            (Some(join), "joined")
        } else {
            (None, "no eligible focused group")
        };
        debug!(?id, policy = ?decision.group_policy, anchor = ?target.and_then(OpeningGroup::anchor), reason, "resolved opening group placement");
        target
    }

    pub(super) fn apply_opening_decision(
        &mut self,
        view: crate::desktop::ViewId,
        decision: &mut OpeningDecision,
        error: Option<RuleResolutionError>,
        pointer: Option<(f64, f64)>,
    ) {
        if let Some(error) = error {
            let identity = decision.identity();
            warn!(
                ?view,
                backend = identity.backend().as_str(),
                app_id = identity.app_id(),
                %error,
                "opening-rule resolution failed; using protocol defaults"
            );
        }
        let report = self.desktop.apply_opening_policy(
            view,
            &decision.effective_policy(),
            decision.launch_workspace.is_none() && decision.allows_workspace_reassignment(),
            pointer,
        );
        decision.group_policy =
            decision
                .policy()
                .group()
                .unwrap_or(if self.desktop.opening_group_enabled() {
                    WindowGroupRule::Join
                } else {
                    WindowGroupRule::Never
                });
        decision.group_position = self.desktop.opening_group_position();
        let adopts_mapped_children = self.desktop.scratchpad_claim_has_mapped_children(view)
            && self.desktop.clone().claim_scratchpad(
                view,
                decision.identity(),
                decision.policy(),
                pointer,
            );
        if adopts_mapped_children {
            self.capture_resize_presentation();
        }
        let scratchpad =
            self.desktop
                .claim_scratchpad(view, decision.identity(), decision.policy(), pointer);
        if scratchpad && let Some(workspace) = decision.launch_workspace.take() {
            debug!(
                ?view,
                ?workspace,
                "scratchpad took precedence over the launch workspace"
            );
        }
        if adopts_mapped_children && scratchpad {
            self.stage_resize_transaction();
        }
        decision.geometry_restored =
            !scratchpad && self.restore_remembered_geometry(view, decision);
        decision.workspace_floating_defaults = self.desktop.workspace_opening_floating_defaults();
        decision.workspace_floating_default = self.desktop.reconcile_workspace_opening_floating(
            view,
            None,
            decision.explicit_floating(),
            &decision.workspace_floating_defaults,
        );
        decision.monitor_missing = report.monitor_missing;
        decision.geometry_deferred = report.geometry_deferred;
        if report.monitor_missing {
            warn!(
                ?view,
                monitors = ?decision.policy().monitors(),
                "opening-rule monitor is unavailable; retaining fallback workspace"
            );
        }
        if report.special_unavailable {
            let rule = decision
                .rules()
                .iter()
                .enumerate()
                .rev()
                .find_map(|(index, rule)| {
                    (rule.matcher().matches(decision.identity())
                        && rule.policy().special() == decision.policy().special())
                    .then_some(index)
                });
            warn!(
                ?view,
                ?rule,
                special = ?decision.policy().special(),
                "opening-rule special workspace limit reached; using numbered placement"
            );
        }
        if report.geometry_deferred {
            if let Some(workspace) = decision.launch_workspace {
                debug!(
                    ?view,
                    ?workspace,
                    "launch geometry deferred without a workspace work area"
                );
            } else {
                warn!(
                    ?view,
                    "opening-rule geometry could not resolve without an output work area"
                );
            }
        }
        let identity = decision.identity();
        debug!(
            ?view,
            rule_generation = decision.generation(),
            backend = identity.backend().as_str(),
            app_id = identity.app_id(),
            dialog = identity.is_dialog(),
            transient = identity.is_transient(),
            at_startup = identity.is_at_startup(),
            policy = ?decision.policy(),
            launch = ?decision.launch,
            launch_workspace = ?decision.launch_workspace,
            effective = ?decision.launch.map(|launch| launch.apply(decision.policy())),
            workspace_floating_default = decision.workspace_floating_default,
            "resolved immutable opening policy"
        );
    }
}

fn client_state_request_allowed(
    policy: Option<&OpeningPolicy>,
    request: ClientStateRequest,
) -> bool {
    let configured = policy.and_then(|policy| match request {
        ClientStateRequest::Maximize => policy.maximize_requests(),
        ClientStateRequest::Minimize => policy.minimize_requests(),
        ClientStateRequest::Fullscreen => policy.fullscreen_requests(),
        ClientStateRequest::Stacking => policy.stacking_requests(),
    });
    configured != Some(false)
}

#[cfg(test)]
mod tests {
    use std::{path::Path, time::Instant};

    use sweets_config::{ViewIdentity, load_source};

    use super::{
        ClientStateRequest, OpeningDecision, OpeningRuleSet, STARTUP_WINDOW,
        client_state_request_allowed,
    };

    #[test]
    fn re_resolving_group_admission_uses_the_position_retained_before_reload() {
        let config = load_source(
            Path::new("/test/group-opening.lua"),
            br#"sweets.tabs({ new_window = "group", new_tab_position = "end" })"#,
        )
        .expect("config");
        let mut shell = super::ShellState::new(&config);
        shell
            .desktop
            .sync_outputs(vec![crate::desktop::OutputDescriptor::new(
                crate::desktop::OutputIdentity::new("test", "", "", ""),
                "test".to_owned(),
                crate::layout::LayoutRect::new((0, 0), (1000, 700)),
            )]);
        let anchor = shell.desktop.create_view(false).expect("anchor");
        assert!(shell.desktop.map_view(anchor));
        assert!(shell.desktop.group_toggle());
        let sibling = shell.desktop.create_view(false).expect("sibling");
        let placement = shell
            .desktop
            .resolve_opening_group(sibling, Default::default());
        shell.desktop.stage_opening_group(sibling, placement);
        assert!(shell.desktop.map_view_with_focus(sibling, false));

        let pending = shell.desktop.create_view(false).expect("pending");
        let (mut decision, error) = shell.opening_rules.resolve(ViewIdentity::xdg(
            Some("pending".to_owned()),
            None,
            false,
            false,
        ));
        shell.apply_opening_decision(pending, &mut decision, error, None);
        decision.group_target = shell.resolve_tab_opening(pending, &decision);

        shell
            .desktop
            .replace_tabs(sweets_config::TabsConfig::default());
        let placement = shell.resolve_tab_opening(pending, &decision);
        shell.desktop.stage_opening_group(pending, placement);
        assert!(shell.desktop.map_view_with_focus(pending, false));
        assert_eq!(
            shell.desktop.group_members(pending),
            [anchor, sibling, pending]
        );
    }

    #[test]
    fn client_state_requests_default_allowed_and_each_rule_veto_is_independent() {
        let config = load_source(
            Path::new("/test/requests.lua"),
            br#"
                sweets.window_rule({
                    app_id = "game",
                    maximize_requests = false,
                    minimize_requests = true,
                    fullscreen_requests = false,
                })
                sweets.window_rule({ app_id = "wine", stacking_requests = false })
            "#,
        )
        .unwrap_or_else(|error| panic!("request rule should load: {error}"));
        let policy = |app_id: &str| {
            config
                .resolve_opening_policy(&ViewIdentity::xdg(
                    Some(app_id.to_owned()),
                    None,
                    false,
                    false,
                ))
                .unwrap_or_else(|error| panic!("request rule should resolve: {error}"))
        };
        let (game, wine) = (policy("game"), policy("wine"));
        let requests = [
            ClientStateRequest::Maximize,
            ClientStateRequest::Minimize,
            ClientStateRequest::Fullscreen,
            ClientStateRequest::Stacking,
        ];
        for (request, game_allowed) in requests.into_iter().zip([false, true, false, true]) {
            assert!(client_state_request_allowed(None, request), "{request:?}");
            assert_eq!(
                client_state_request_allowed(Some(&game), request),
                game_allowed,
                "game {request:?}"
            );
            assert_eq!(
                client_state_request_allowed(Some(&wine), request),
                request != ClientStateRequest::Stacking,
                "wine {request:?}"
            );
        }
    }

    #[test]
    fn generic_placement_keeps_transient_with_parent_but_explicit_rule_can_reassign() {
        let identity = ViewIdentity::xdg(Some("dialog".to_owned()), None, true, true);
        let generic = load_source(
            Path::new("/test/generic.lua"),
            br#"sweets.window_rule({ app_id = "dialog", workspace = 2 })"#,
        )
        .unwrap_or_else(|error| panic!("generic rule should load: {error}"));
        let (generic, error) =
            OpeningDecision::resolve(0, generic.window_rules().into(), identity.clone());
        assert!(error.is_none());
        assert!(!generic.allows_workspace_reassignment());

        let explicit = load_source(
            Path::new("/test/explicit.lua"),
            br#"sweets.window_rule({ transient = true, workspace = 2 })"#,
        )
        .unwrap_or_else(|error| panic!("explicit transient rule should load: {error}"));
        let (explicit, error) =
            OpeningDecision::resolve(0, explicit.window_rules().into(), identity.clone());
        assert!(error.is_none());
        assert!(explicit.allows_workspace_reassignment());

        let special = load_source(
            Path::new("/test/special.lua"),
            br#"sweets.window_rule({ transient = true, special = "notes" })"#,
        )
        .expect("explicit special rule");
        let (special, error) = OpeningDecision::resolve(0, special.window_rules().into(), identity);
        assert!(error.is_none());
        assert!(special.allows_workspace_reassignment());
    }

    #[test]
    fn rule_set_replacement_changes_only_later_decisions() {
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);
        let first = load_source(
            Path::new("/test/first.lua"),
            br#"sweets.window_rule({ app_id = "app", workspace = 2, corner_radius = 4 })"#,
        )
        .unwrap_or_else(|error| panic!("first rule should load: {error}"));
        let second = load_source(
            Path::new("/test/second.lua"),
            br#"
                sweets.window_rule({
                    app_id = "app",
                    workspace = 3,
                    corner_radius = {
                        top_left = 10,
                        top_right = 20,
                        bottom_right = 30,
                        bottom_left = 40,
                    },
                })
            "#,
        )
        .unwrap_or_else(|error| panic!("second rule should load: {error}"));

        let first_set = super::OpeningRuleSet::new(4, first.window_rules());
        let (retained, error) = first_set.resolve(identity.clone());
        assert!(error.is_none());
        let second_set = super::OpeningRuleSet::new(7, second.window_rules());
        let (latest, error) = second_set.resolve(identity);
        assert!(error.is_none());

        assert_eq!(retained.generation(), 4);
        assert_eq!(retained.policy().workspace(), Some(2));
        assert_eq!(
            retained
                .policy()
                .corner_radius()
                .map(|radius| radius.corners()),
            Some([4; 4])
        );
        assert_eq!(latest.generation(), 7);
        assert_eq!(latest.policy().workspace(), Some(3));
        assert_eq!(
            latest
                .policy()
                .corner_radius()
                .map(|radius| radius.corners()),
            Some([10, 20, 30, 40])
        );
    }

    /// the window is measured from compositor start, so reloading cannot reopen it
    #[test]
    fn a_reload_does_not_extend_the_startup_window() {
        let config = load_source(
            Path::new("/test/startup.lua"),
            br#"sweets.window_rule({ app_id = "chat", at_startup = true, workspace = 4 })"#,
        )
        .unwrap_or_else(|error| panic!("startup rule should load: {error}"));
        let identity = ViewIdentity::xdg(Some("chat".to_owned()), None, false, false);

        let mut rules = OpeningRuleSet::new(0, config.window_rules());
        let (decision, _) = rules.resolve(identity.clone());
        assert_eq!(decision.policy().workspace(), Some(4));

        let elapsed = STARTUP_WINDOW + STARTUP_WINDOW;
        rules = rules.started_at(
            Instant::now()
                .checked_sub(elapsed)
                .unwrap_or_else(|| panic!("the test clock should reach {elapsed:?} ago")),
        );
        rules.replace(1, config.window_rules());

        let (decision, _) = rules.resolve(identity);
        assert!(!decision.identity().is_at_startup());
        assert_eq!(decision.policy().workspace(), None);
    }
}
