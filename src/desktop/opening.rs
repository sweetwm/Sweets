use super::{
    DesktopState, SizeHintFloatingReason, StackingClass, ViewId, ViewLifecycle, ViewMode,
    WorkspaceId, floating,
};
use crate::layout::LayoutRect;
use sweets_config::{
    OpeningPolicy, RuleLength, RulePosition, RuleSize, WindowAnchor, WindowStacking,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct OpeningPlacementReport {
    pub(crate) monitor_missing: bool,
    pub(crate) special_unavailable: bool,
    pub(crate) geometry_deferred: bool,
}

impl DesktopState {
    /// reconciles a pending view with its current numbered workspace destination
    pub(crate) fn reconcile_workspace_opening_floating(
        &mut self,
        id: ViewId,
        previous: Option<u8>,
        explicit: Option<bool>,
        defaults: &[bool; sweets_config::WORKSPACE_COUNT_MAX as usize],
    ) -> Option<u8> {
        if explicit.is_some() {
            return None;
        }
        let number = self
            .view(id)
            .and_then(|view| view.workspace.numbered())
            .map(WorkspaceId::number);
        let wants_floating = number
            .and_then(|number| defaults.get(usize::from(number - 1)).copied())
            .unwrap_or(false);
        if previous.is_some() {
            if previous == number && wants_floating {
                return previous;
            }
            self.set_unmapped_floating(id, false);
        }
        if wants_floating && self.set_unmapped_floating(id, true) {
            return number;
        }
        None
    }

    pub(crate) fn apply_opening_policy(
        &mut self,
        id: ViewId,
        policy: &OpeningPolicy,
        allow_workspace_reassignment: bool,
        pointer: Option<(f64, f64)>,
    ) -> OpeningPlacementReport {
        let mut report = OpeningPlacementReport::default();
        if !self
            .view(id)
            .is_some_and(|view| view.lifecycle == ViewLifecycle::Unmapped)
        {
            return report;
        }

        let target_workspace = allow_workspace_reassignment
            .then(|| {
                let monitor_output = policy.monitor().and_then(|monitor| {
                    let output = self
                        .outputs
                        .iter()
                        .filter(|output| monitor.matches(&output.monitor_identity.borrowed()))
                        .min_by(|left, right| left.name.cmp(&right.name))
                        .map(|output| output.id);
                    report.monitor_missing = output.is_none();
                    output
                });
                policy
                    .workspace()
                    .and_then(WorkspaceId::from_number)
                    .and_then(|workspace| {
                        self.resolve_workspace_request(
                            workspace,
                            monitor_output.or(self.selected_output),
                        )
                    })
                    .or_else(|| {
                        let monitor = policy.monitor()?;
                        let output = self
                            .outputs
                            .iter()
                            .filter(|output| monitor.matches(&output.monitor_identity.borrowed()))
                            .min_by(|left, right| left.name.cmp(&right.name))?;
                        self.workspace_for_output_name(&output.name)
                    })
            })
            .flatten();
        if let Some(workspace) =
            target_workspace.filter(|workspace| self.workspace_enabled(*workspace))
        {
            self.set_unmapped_workspace(id, workspace.into());
        }
        if allow_workspace_reassignment
            && let Some(name) = policy.special()
            && !self.place_unmapped_in_special(id, name)
        {
            report.special_unavailable = true;
            if let Some(workspace) = self.selected_numbered_workspace_id() {
                self.set_unmapped_workspace(id, workspace.into());
            }
        }

        self.set_rule_size_bounds(
            id,
            super::RuleSizeBounds {
                minimum: policy.min_size(),
                maximum: policy.max_size(),
            },
        );
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.keep_aspect_ratio = policy.keep_aspect_ratio().unwrap_or(false);
        }
        if let Some(width) = policy.column_width() {
            self.set_opening_column_width(id, width);
        }
        if let Some(floating) = policy.floating() {
            self.set_unmapped_floating(id, floating);
        }
        if policy.size().is_some() || policy.position().is_some() {
            report.geometry_deferred =
                !self.set_opening_floating_geometry(id, policy.size(), policy.position(), pointer);
        }
        if policy.pinned() == Some(true) {
            let outcome = self.set_view_pinned(id, true);
            if !outcome.changed() {
                tracing::debug!(
                    ?id,
                    reason = outcome.as_str(),
                    "opening rule did not pin this window"
                );
            }
        }
        if policy.focus() == Some(false) {
            self.set_auto_focus_on_map(id, false);
        }
        if let Some(stacking) = policy.stacking() {
            self.set_stacking_class(id, stacking_class(stacking));
        }
        if let Some(maximized) = policy.maximized() {
            self.set_maximized(id, maximized);
        }
        if let Some(fullscreen) = policy.fullscreen() {
            self.set_fullscreen(id, None, fullscreen);
        }
        report
    }

    pub(crate) fn apply_size_hint_opening_policy(
        &mut self,
        id: ViewId,
        explicit_floating: Option<bool>,
    ) -> Option<SizeHintFloatingReason> {
        let view = self.view(id)?;
        if explicit_floating.is_some()
            || view.lifecycle != ViewLifecycle::Unmapped
            || view.mode != ViewMode::Tiled
        {
            return None;
        }
        let reason = self
            .effective_size_hints(id)
            .floating_reason(self.prospective_tiled_content_size(id))?;
        if !self.set_unmapped_floating(id, true) {
            return None;
        }
        if let Some(target) = self.initial_content_target(id) {
            self.set_initial_floating_size(id, target.size);
        }
        Some(reason)
    }

    fn workspace_for_output_name(&self, name: &str) -> Option<WorkspaceId> {
        self.outputs
            .iter()
            .find(|output| output.name == name)
            .and_then(|output| output.workspace)
    }

    pub(super) fn set_unmapped_workspace(
        &mut self,
        id: ViewId,
        workspace: super::WorkspaceRef,
    ) -> bool {
        let Some(view) = self
            .views
            .iter_mut()
            .find(|view| view.id == id && view.lifecycle == ViewLifecycle::Unmapped)
        else {
            return false;
        };
        if view.workspace == workspace {
            return false;
        }
        view.workspace = workspace;
        if view.mode == ViewMode::Floating {
            view.floating_geometry = None;
        }
        true
    }

    fn set_unmapped_floating(&mut self, id: ViewId, floating: bool) -> bool {
        let geometry = floating
            .then(|| {
                self.bounds_for_view(id)
                    .map(|bounds| self.initial_floating_geometry(id, bounds))
            })
            .flatten();
        let Some(view) = self
            .views
            .iter_mut()
            .find(|view| view.id == id && view.lifecycle == ViewLifecycle::Unmapped)
        else {
            return false;
        };
        let mode = if floating {
            ViewMode::Floating
        } else {
            ViewMode::Tiled
        };
        if view.mode == mode {
            return false;
        }
        view.mode = mode;
        view.floating_geometry = geometry;
        true
    }

    fn set_opening_floating_geometry(
        &mut self,
        id: ViewId,
        size: Option<RuleSize>,
        position: Option<RulePosition>,
        pointer: Option<(f64, f64)>,
    ) -> bool {
        let output_bounds = self
            .view(id)
            .and_then(|view| self.full_bounds_for_workspace(view.workspace));
        let Some(bounds) = self.bounds_for_view(id) else {
            return false;
        };
        if let Some(size) = size {
            self.set_initial_floating_size(
                id,
                (
                    resolve_length(size.width(), bounds.size.0),
                    resolve_length(size.height(), bounds.size.1),
                ),
            );
        }
        let geometry = self
            .view(id)
            .and_then(|view| view.floating_geometry)
            .unwrap_or_else(|| floating::initial_geometry(bounds));
        let geometry = position
            .map(|position| {
                position_geometry(bounds, output_bounds, geometry.size, position, pointer)
            })
            .unwrap_or(geometry);
        let geometry = clamp_contained(geometry, bounds);
        let Some(view) = self
            .views
            .iter_mut()
            .find(|view| view.id == id && view.lifecycle == ViewLifecycle::Unmapped)
        else {
            return false;
        };
        view.mode = ViewMode::Floating;
        view.floating_geometry = Some(geometry);
        true
    }

    pub(crate) fn refresh_pointer_opening_position(
        &mut self,
        id: ViewId,
        position: Option<RulePosition>,
        pointer: Option<(f64, f64)>,
    ) {
        if position == Some(RulePosition::Pointer) {
            self.set_opening_floating_geometry(id, None, position, pointer);
        }
    }
}

pub(super) fn resolve_length(value: RuleLength, extent: i32) -> i32 {
    let value = if value.is_fraction() {
        value.value() * f64::from(extent.max(1))
    } else {
        value.value()
    };
    value.floor().clamp(1.0, f64::from(i32::MAX)) as i32
}

fn resolve_offset(value: RuleLength, extent: i32) -> i32 {
    let value = if value.is_fraction() {
        value.value() * f64::from(extent.max(1))
    } else {
        value.value()
    };
    value.floor().clamp(0.0, f64::from(i32::MAX)) as i32
}

fn position_geometry(
    bounds: LayoutRect,
    output_bounds: Option<LayoutRect>,
    size: (i32, i32),
    position: RulePosition,
    pointer: Option<(f64, f64)>,
) -> LayoutRect {
    let location = match position {
        RulePosition::Anchor(anchor) => anchor_location(bounds, size, anchor),
        RulePosition::Coordinates(x, y) => (
            bounds
                .location
                .0
                .saturating_add(resolve_length(x, bounds.size.0)),
            bounds
                .location
                .1
                .saturating_add(resolve_length(y, bounds.size.1)),
        ),
        RulePosition::AnchoredOffset(anchor, x, y) => {
            let base = anchor_location(bounds, size, anchor);
            let x = resolve_offset(x, bounds.size.0);
            let y = resolve_offset(y, bounds.size.1);
            let dx = match anchor {
                WindowAnchor::TopRight | WindowAnchor::Right | WindowAnchor::BottomRight => -x,
                _ => x,
            };
            let dy = match anchor {
                WindowAnchor::BottomLeft | WindowAnchor::Bottom | WindowAnchor::BottomRight => -y,
                _ => y,
            };
            (base.0.saturating_add(dx), base.1.saturating_add(dy))
        }
        RulePosition::Pointer => match (pointer, output_bounds) {
            (Some((x, y)), Some(output))
                if x >= f64::from(output.location.0)
                    && y >= f64::from(output.location.1)
                    && x < f64::from(output.location.0.saturating_add(output.size.0))
                    && y < f64::from(output.location.1.saturating_add(output.size.1)) =>
            {
                (
                    (x - f64::from(size.0) / 2.0).round() as i32,
                    (y - f64::from(size.1) / 2.0).round() as i32,
                )
            }
            (None, _) => {
                tracing::debug!("pointer placement fell back to center: no input pointer position");
                anchor_location(bounds, size, WindowAnchor::Center)
            }
            _ => {
                tracing::debug!(
                    "pointer placement fell back to center: pointer is outside opening output"
                );
                anchor_location(bounds, size, WindowAnchor::Center)
            }
        },
    };
    LayoutRect::new(location, size)
}

fn anchor_location(bounds: LayoutRect, size: (i32, i32), anchor: WindowAnchor) -> (i32, i32) {
    let left = bounds.location.0;
    let center_x = left.saturating_add((bounds.size.0 - size.0) / 2);
    let right = left.saturating_add(bounds.size.0 - size.0);
    let top = bounds.location.1;
    let center_y = top.saturating_add((bounds.size.1 - size.1) / 2);
    let bottom = top.saturating_add(bounds.size.1 - size.1);
    match anchor {
        WindowAnchor::Center => (center_x, center_y),
        WindowAnchor::TopLeft => (left, top),
        WindowAnchor::Top => (center_x, top),
        WindowAnchor::TopRight => (right, top),
        WindowAnchor::Left => (left, center_y),
        WindowAnchor::Right => (right, center_y),
        WindowAnchor::BottomLeft => (left, bottom),
        WindowAnchor::Bottom => (center_x, bottom),
        WindowAnchor::BottomRight => (right, bottom),
    }
}

pub(super) fn clamp_contained(geometry: LayoutRect, bounds: LayoutRect) -> LayoutRect {
    let bounds_size = (bounds.size.0.max(1), bounds.size.1.max(1));
    let size = (
        geometry.size.0.max(1).min(bounds_size.0),
        geometry.size.1.max(1).min(bounds_size.1),
    );
    let maximum = (
        bounds.location.0.saturating_add(bounds_size.0 - size.0),
        bounds.location.1.saturating_add(bounds_size.1 - size.1),
    );
    LayoutRect::new(
        (
            geometry.location.0.clamp(bounds.location.0, maximum.0),
            geometry.location.1.clamp(bounds.location.1, maximum.1),
        ),
        size,
    )
}

fn stacking_class(stacking: WindowStacking) -> StackingClass {
    match stacking {
        WindowStacking::Normal => StackingClass::Normal,
        WindowStacking::Above => StackingClass::Above,
        WindowStacking::Below => StackingClass::Below,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{OutputDescriptor, WindowSizeHints, WorkspaceOverrides};
    use std::path::Path;
    use sweets_config::{ViewIdentity, load_source};

    fn policy(source: &str, identity: &ViewIdentity) -> OpeningPolicy {
        let config = load_source(Path::new("/test/opening.lua"), source.as_bytes())
            .unwrap_or_else(|error| panic!("test configuration should load: {error}"));
        config
            .resolve_opening_policy(identity)
            .unwrap_or_else(|error| panic!("test policy should resolve: {error}"))
    }

    fn desktop() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (1_000, 800))),
            OutputDescriptor::test("right", LayoutRect::new((1_000, 0), (1_200, 900))),
        ]);
        desktop.set_output_work_areas(&[
            ("left".to_owned(), LayoutRect::new((0, 40), (1_000, 760))),
            (
                "right".to_owned(),
                LayoutRect::new((1_000, 30), (1_200, 870)),
            ),
        ]);
        desktop
    }

    #[test]
    fn workspace_floating_default_uses_destination_and_yields_to_explicit_policy() {
        let config = load_source(
            Path::new("/test/workspace.lua"),
            br#"sweets.workspace(2, { open_as_floating = true })"#,
        )
        .expect("workspace rule loads");
        let mut desktop = desktop();
        desktop
            .replace_workspace_overrides(WorkspaceOverrides::from_rules(config.workspace_rules()));
        let defaults = desktop.workspace_opening_floating_defaults();
        let second = WorkspaceId::from_number(2).expect("second workspace");
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);

        let ordinary = desktop.create_view(false).expect("pending view");
        desktop.set_unmapped_workspace(ordinary, second.into());
        assert_eq!(
            desktop.reconcile_workspace_opening_floating(ordinary, None, None, &defaults),
            Some(2)
        );
        assert!(desktop.is_floating(ordinary));
        desktop.set_unmapped_workspace(
            ordinary,
            WorkspaceId::from_number(1).expect("first workspace").into(),
        );
        assert_eq!(
            desktop.reconcile_workspace_opening_floating(ordinary, Some(2), None, &defaults),
            None
        );
        assert!(!desktop.is_floating(ordinary));

        let tiled = desktop.create_view(false).expect("pending view");
        desktop.set_unmapped_workspace(tiled, second.into());
        let explicit_tiled = policy(
            r#"sweets.window_rule({ app_id = "app", floating = false })"#,
            &identity,
        );
        desktop.apply_opening_policy(tiled, &explicit_tiled, true, None);
        assert_eq!(
            desktop.reconcile_workspace_opening_floating(
                tiled,
                None,
                explicit_tiled.floating(),
                &defaults,
            ),
            None
        );
        assert!(!desktop.is_floating(tiled));

        let dialog = desktop.create_view(true).expect("pending dialog");
        desktop.set_unmapped_workspace(dialog, second.into());
        assert_eq!(
            desktop.reconcile_workspace_opening_floating(dialog, None, None, &defaults),
            None
        );
        assert!(desktop.is_floating(dialog));

        let floating = desktop.create_view(false).expect("pending view");
        desktop.set_unmapped_workspace(floating, second.into());
        let explicit_floating = policy(
            r#"sweets.window_rule({ app_id = "app", floating = true })"#,
            &identity,
        );
        desktop.apply_opening_policy(floating, &explicit_floating, true, None);
        assert_eq!(
            desktop.reconcile_workspace_opening_floating(
                floating,
                None,
                explicit_floating.floating(),
                &defaults,
            ),
            None
        );
        assert!(desktop.is_floating(floating));

        let existing_float = desktop.create_view(false).expect("pending view");
        desktop.set_unmapped_workspace(existing_float, second.into());
        assert_eq!(
            desktop.reconcile_workspace_opening_floating(existing_float, None, None, &defaults),
            Some(2)
        );
        desktop.map_view(existing_float);
        desktop.map_view(ordinary);
        desktop.replace_workspace_overrides(WorkspaceOverrides::default());
        assert!(!desktop.is_floating(ordinary));
        assert!(desktop.is_floating(existing_float));
    }

    #[test]
    fn opening_description_resolves_at_the_pre_map_fence() {
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);
        let policy = policy(
            r#"sweets.window_rule({ app_id = "app", monitor = { make = "DEL", serial = "B" } })"#,
            &identity,
        );
        let mut desktop = DesktopState::default();
        let target = OutputDescriptor::test("DP-2", LayoutRect::new((800, 0), (800, 600)))
            .with_monitor_identity(crate::desktop::MonitorOutputIdentity {
                connector: "DP-2".to_owned(),
                make: Some("DEL".to_owned()),
                model: Some("Panel".to_owned()),
                serial: Some("B".to_owned()),
            });
        desktop.sync_outputs(vec![
            OutputDescriptor::test("DP-1", LayoutRect::new((0, 0), (800, 600))),
            target,
        ]);
        let id = desktop
            .create_view(false)
            .expect("view allocation succeeds");
        assert_eq!(
            desktop.apply_opening_policy(id, &policy, true, None),
            OpeningPlacementReport::default()
        );
        assert_eq!(desktop.output_name_for_view(id), Some("DP-2"));
    }

    #[test]
    fn monitor_size_position_focus_and_stacking_apply_before_map() {
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);
        let policy = policy(
            r#"
                sweets.window_rule({
                    app_id = "app",
                    monitor = "right",
                    focus = false,
                    size = { 0.5, 500 },
                    position = "bottom-right",
                    stacking = "above",
                })
            "#,
            &identity,
        );
        let mut desktop = desktop();
        let id = desktop.create_view(false).unwrap_or(ViewId(0));

        assert_eq!(
            desktop.apply_opening_policy(id, &policy, true, None),
            OpeningPlacementReport::default()
        );
        assert!(desktop.is_floating(id));
        assert_eq!(
            desktop
                .workspace_for_view(id)
                .and_then(|workspace| workspace.numbered())
                .map(WorkspaceId::number),
            Some(2)
        );
        assert_eq!(
            desktop.initial_target(id),
            Some(LayoutRect::new((1_596, 396), (604, 504)))
        );
        assert!(!desktop.auto_focus_on_map(id));
        assert_eq!(desktop.stacking_class(id), StackingClass::Above);
    }

    #[test]
    fn geometry_respects_hints_and_every_anchor() {
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);
        let mut desktop = desktop();
        for (anchor, expected) in [
            ("center", (348, 318)),
            ("top-left", (0, 40)),
            ("top", (348, 40)),
            ("top-right", (696, 40)),
            ("left", (0, 318)),
            ("right", (696, 318)),
            ("bottom-left", (0, 596)),
            ("bottom", (348, 596)),
            ("bottom-right", (696, 596)),
        ] {
            let policy = policy(
                &format!(
                    r#"sweets.window_rule({{
                        app_id = "app",
                        size = {{ 280, 180 }},
                        position = "{anchor}",
                    }})"#
                ),
                &identity,
            );
            let id = desktop.create_view(false).unwrap_or(ViewId(0));
            desktop.set_size_hints(
                id,
                WindowSizeHints {
                    minimum: Some((300, 200)),
                    ..Default::default()
                },
            );
            desktop.apply_opening_policy(id, &policy, true, None);
            assert_eq!(
                desktop.initial_target(id).map(|geometry| geometry.location),
                Some(expected),
                "{anchor}"
            );
            desktop.remove_view(id);
        }
    }

    #[test]
    fn offset_anchors_pointer_and_output_fallback() {
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);
        let mut desktop = desktop();
        for (anchor, expected) in [
            ("center", (380, 342)),
            ("top-left", (32, 64)),
            ("top", (380, 64)),
            ("top-right", (664, 64)),
            ("left", (32, 342)),
            ("right", (664, 342)),
            ("bottom-left", (32, 572)),
            ("bottom", (380, 572)),
            ("bottom-right", (664, 572)),
        ] {
            let policy = policy(
                &format!(
                    r#"sweets.window_rule({{
                    app_id = "app", size = {{ 300, 200 }},
                    position = {{ anchor = "{anchor}", x = 32, y = 24 }},
                }})"#
                ),
                &identity,
            );
            let id = desktop.create_view(false).unwrap_or(ViewId(0));
            desktop.apply_opening_policy(id, &policy, true, None);
            assert_eq!(
                desktop.initial_target(id).map(|rect| rect.location),
                Some(expected),
                "{anchor}"
            );
            desktop.remove_view(id);
        }
        let fractional = policy(
            r#"sweets.window_rule({ app_id = "app", size = { 300, 200 },
                position = { anchor = "bottom-right", x = 0.1, y = 0.1 } })"#,
            &identity,
        );
        let id = desktop.create_view(false).unwrap_or(ViewId(0));
        desktop.apply_opening_policy(id, &fractional, true, None);
        assert_eq!(
            desktop.initial_target(id).map(|rect| rect.location),
            Some((596, 520))
        );
        desktop.remove_view(id);

        let pointer = policy(
            r#"sweets.window_rule({ app_id = "app", size = { 300, 200 }, position = "pointer" })"#,
            &identity,
        );
        for (point, expected) in [
            (Some((500.0, 400.0)), (348, 298)),
            (Some((990.0, 790.0)), (696, 596)),
            (Some((1500.0, 400.0)), (348, 318)),
            (None, (348, 318)),
        ] {
            let id = desktop.create_view(false).unwrap_or(ViewId(0));
            desktop.apply_opening_policy(id, &pointer, true, point);
            assert_eq!(
                desktop.initial_target(id).map(|rect| rect.location),
                Some(expected),
                "{point:?}"
            );
            desktop.remove_view(id);
        }
    }

    #[test]
    fn pointer_rule_repositions_after_spawn_origin_selects_another_output() {
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);
        let policy = policy(
            r#"sweets.window_rule({ app_id = "app", size = { 300, 200 }, position = "pointer" })"#,
            &identity,
        );
        let mut desktop = desktop();
        let origin = desktop.spawn_origin_workspace();
        assert!(desktop.switch_workspace(WorkspaceId::from_number(2).expect("second workspace")));
        let id = desktop.create_view(false).expect("pending view");
        desktop.apply_opening_policy(id, &policy, true, Some((1500.0, 450.0)));
        assert_eq!(
            desktop.place_unmapped_at_origin(id, origin),
            Some(super::super::OriginPlacement::Moved)
        );
        desktop.refresh_pointer_opening_position(id, policy.position(), Some((1500.0, 450.0)));
        assert_eq!(
            desktop.initial_target(id).map(|rect| rect.location),
            Some((348, 318))
        );
    }

    #[test]
    fn missing_monitor_falls_back_and_explicit_tiling_overrides_dialog_default() {
        let identity = ViewIdentity::xdg(Some("dialog".to_owned()), None, true, true);
        let policy = policy(
            r#"
                sweets.window_rule({
                    app_id = "dialog",
                    monitor = "missing",
                    floating = false,
                    maximized = true,
                })
            "#,
            &identity,
        );
        let mut desktop = desktop();
        let id = desktop.create_view(true).unwrap_or(ViewId(0));

        let report = desktop.apply_opening_policy(id, &policy, true, None);
        assert!(report.monitor_missing);
        assert!(!desktop.is_floating(id));
        assert!(desktop.is_maximized(id));
        assert_eq!(
            desktop
                .workspace_for_view(id)
                .and_then(|workspace| workspace.numbered())
                .map(WorkspaceId::number),
            Some(1)
        );
    }

    #[test]
    fn xdg_size_hints_float_incompatible_tiles_unless_rule_overrides() {
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);
        let mut desktop = desktop();

        let maximum_limited = desktop.create_view(false).unwrap_or(ViewId(0));
        assert_eq!(
            desktop.apply_size_hint_opening_policy(maximum_limited, None),
            None
        );
        desktop.set_size_hints(
            maximum_limited,
            WindowSizeHints {
                maximum: Some((500, 0)),
                ..Default::default()
            },
        );
        assert_eq!(
            desktop.apply_size_hint_opening_policy(maximum_limited, None),
            Some(SizeHintFloatingReason::MaximumBelowTile)
        );
        assert!(desktop.is_floating(maximum_limited));
        desktop.remove_view(maximum_limited);

        let fixed_axis = desktop.create_view(false).unwrap_or(ViewId(0));
        desktop.set_size_hints(
            fixed_axis,
            WindowSizeHints {
                minimum: Some((0, 200)),
                maximum: Some((2_000, 200)),
                ..Default::default()
            },
        );
        assert_eq!(
            desktop.apply_size_hint_opening_policy(fixed_axis, None),
            Some(SizeHintFloatingReason::FixedAxis)
        );
        assert!(desktop.is_floating(fixed_axis));
        desktop.remove_view(fixed_axis);

        let fitting = desktop.create_view(false).unwrap_or(ViewId(0));
        desktop.set_size_hints(
            fitting,
            WindowSizeHints {
                maximum: Some((2_000, 2_000)),
                ..Default::default()
            },
        );
        assert_eq!(desktop.apply_size_hint_opening_policy(fitting, None), None);
        assert!(!desktop.is_floating(fitting));
        desktop.map_view(fitting);
        desktop.set_size_hints(
            fitting,
            WindowSizeHints {
                maximum: Some((500, 200)),
                ..Default::default()
            },
        );
        assert_eq!(desktop.apply_size_hint_opening_policy(fitting, None), None);
        assert!(!desktop.is_floating(fitting));
        desktop.remove_view(fitting);

        let tiled = policy(
            r#"sweets.window_rule({ app_id = "app", floating = false })"#,
            &identity,
        );
        let forced_tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        desktop.set_size_hints(
            forced_tiled,
            WindowSizeHints {
                minimum: Some((500, 200)),
                maximum: Some((500, 200)),
                ..Default::default()
            },
        );
        desktop.apply_opening_policy(forced_tiled, &tiled, true, None);
        assert_eq!(
            desktop.apply_size_hint_opening_policy(forced_tiled, tiled.floating()),
            None
        );
        assert!(!desktop.is_floating(forced_tiled));
    }

    #[test]
    fn workspace_pixel_coordinates_clamp_and_fullscreen_uses_output_bounds() {
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);
        let floating = policy(
            r#"
                sweets.window_rule({
                    app_id = "app",
                    workspace = 2,
                    size = { 300, 200 },
                    position = { 2000, 2000 },
                    stacking = "below",
                })
            "#,
            &identity,
        );
        let mut desktop = desktop();
        let floating_id = desktop.create_view(false).unwrap_or(ViewId(0));
        desktop.apply_opening_policy(floating_id, &floating, true, None);
        assert_eq!(
            desktop.initial_target(floating_id),
            Some(LayoutRect::new((1_896, 696), (304, 204)))
        );
        assert_eq!(desktop.stacking_class(floating_id), StackingClass::Below);

        let fullscreen = policy(
            r#"
                sweets.window_rule({
                    app_id = "app",
                    workspace = 2,
                    fullscreen = true,
                    focus = false,
                })
            "#,
            &identity,
        );
        let fullscreen_id = desktop.create_view(false).unwrap_or(ViewId(0));
        desktop.apply_opening_policy(fullscreen_id, &fullscreen, true, None);
        assert!(desktop.is_fullscreen(fullscreen_id));
        assert_eq!(
            desktop.initial_target(fullscreen_id),
            Some(LayoutRect::new((1_000, 0), (1_200, 900)))
        );
        assert!(!desktop.auto_focus_on_map(fullscreen_id));
    }

    #[test]
    fn focus_false_suppresses_map_without_focus_true_forcing_protocol_policy() {
        let identity = ViewIdentity::xdg(Some("quiet".to_owned()), None, false, false);
        let mut desktop = desktop();
        let existing = desktop.create_view(false).unwrap_or(ViewId(0));
        desktop.map_view(existing);
        assert_eq!(desktop.focused(), Some(existing));

        let quiet = policy(
            r#"sweets.window_rule({ app_id = "quiet", focus = false })"#,
            &identity,
        );
        let quiet_id = desktop.create_view(false).unwrap_or(ViewId(0));
        desktop.apply_opening_policy(quiet_id, &quiet, true, None);
        desktop.map_view_with_focus(quiet_id, desktop.auto_focus_on_map(quiet_id));
        assert_eq!(desktop.focused(), Some(existing));

        let eager = policy(
            r#"sweets.window_rule({ app_id = "quiet", focus = true })"#,
            &identity,
        );
        let eager_id = desktop.create_view(false).unwrap_or(ViewId(0));
        desktop.set_auto_focus_on_map(eager_id, false);
        desktop.apply_opening_policy(eager_id, &eager, true, None);
        assert!(!desktop.auto_focus_on_map(eager_id));
    }

    #[test]
    fn opening_rule_places_hidden_special_without_revealing_or_focusing_it() {
        let identity = ViewIdentity::xdg(Some("music".to_owned()), None, false, false);
        let policy = policy(
            r#"sweets.window_rule({ app_id = "music", special = "music" })"#,
            &identity,
        );
        let mut desktop = desktop();
        let base = desktop.create_view(false).expect("base view");
        assert!(desktop.map_view(base));
        let selected = desktop.selected_output_name().map(str::to_owned);

        let id = desktop.create_view(false).expect("special view");
        assert_eq!(
            desktop.apply_opening_policy(id, &policy, true, None),
            OpeningPlacementReport::default()
        );
        assert!(desktop.hidden_special_contains(id));
        assert!(desktop.map_view_with_focus(id, false));
        assert_eq!(desktop.focused(), Some(base));
        assert_eq!(desktop.selected_output_name(), selected.as_deref());
        assert!(!desktop.is_visible(id));
        assert_eq!(
            desktop.special_name_for_view(id).map(|name| name.as_str()),
            Some("music")
        );

        assert!(
            desktop.toggle_special_workspace(
                &sweets_config::SpecialName::parse("music").expect("name")
            )
        );
        assert!(desktop.is_visible(id));
        assert_eq!(desktop.focused(), Some(id));
    }

    #[test]
    fn special_rule_reassigns_only_ordinary_windows_and_pin_is_refused() {
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);
        let policy = policy(
            r#"
                sweets.window_rule({ app_id = "app", pin = true })
                sweets.window_rule({ app_id = "app", special = "notes" })
            "#,
            &identity,
        );
        let mut desktop = desktop();
        let id = desktop.create_view(false).expect("ordinary view");
        desktop.apply_opening_policy(id, &policy, true, None);
        assert!(desktop.special_workspace_contains(id));
        assert!(!desktop.is_pinned(id));

        let parent = desktop.create_view(false).expect("parent view");
        let child = desktop
            .create_view_on_workspace_ref(
                true,
                desktop.workspace_for_view(parent).expect("workspace"),
            )
            .expect("transient view");
        desktop.apply_opening_policy(child, &policy, false, None);
        assert_eq!(
            desktop.workspace_for_view(child),
            desktop.workspace_for_view(parent)
        );
    }

    #[test]
    fn seventeenth_special_rule_falls_back_to_numbered_workspace() {
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);
        let policy = policy(
            r#"sweets.window_rule({ app_id = "app", special = "overflow" })"#,
            &identity,
        );
        let mut desktop = desktop();
        for index in 0..sweets_config::MAX_SPECIAL_WORKSPACES {
            let name =
                sweets_config::SpecialName::parse(&format!("name{index}")).expect("valid name");
            assert!(desktop.toggle_special_workspace(&name));
        }
        let id = desktop.create_view(false).expect("view");
        let report = desktop.apply_opening_policy(id, &policy, true, None);
        assert!(report.special_unavailable);
        assert!(!desktop.special_workspace_contains(id));
    }
}
