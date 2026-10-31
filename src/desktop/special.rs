use sweets_config::{MAX_SPECIAL_WORKSPACES, SpecialName};

use super::{
    DesktopState, OutputId, SpecialId, SpecialWorkspace, ViewId, ViewLifecycle, VisibleSpecial,
    WorkspaceRecord, WorkspaceRef,
};
use crate::layout::LayoutRect;

impl DesktopState {
    pub(crate) fn replace_special_config(&mut self, config: sweets_config::SpecialConfig) {
        self.hide_special_on_workspace_change = config.hide_on_workspace_change();
    }

    pub(crate) fn special_hides_on_workspace_change(&self) -> bool {
        self.hide_special_on_workspace_change
    }

    pub(super) fn hide_special_on_changed_outputs(&mut self, outputs: &[OutputId]) {
        if self.hide_special_on_workspace_change
            && self
                .special_output()
                .is_some_and(|host| outputs.contains(&host))
        {
            self.hide_special_workspace();
        }
    }

    /// the output hosting the special workspace that is currently shown
    pub(super) fn special_output(&self) -> Option<OutputId> {
        self.visible_special.map(|visible| visible.output)
    }

    /// the special workspace that is currently shown, as a workspace reference
    pub(super) fn visible_special_ref(&self) -> Option<WorkspaceRef> {
        self.visible_special
            .map(|visible| WorkspaceRef::Special(visible.id))
    }

    /// every live special workspace, shown or not, as workspace references
    pub(super) fn special_refs(&self) -> Vec<WorkspaceRef> {
        self.specials
            .iter()
            .map(|special| WorkspaceRef::Special(special.id))
            .collect()
    }

    pub(crate) fn special_workspace_visible(&self) -> bool {
        self.visible_special.is_some()
    }

    pub(crate) fn special_workspace_active(&self) -> bool {
        self.special_output().is_some() && self.special_output() == self.selected_output
    }

    pub(crate) fn special_obscures_view(&self, id: ViewId) -> bool {
        self.workspace_for_view(id).is_some_and(|workspace| {
            !workspace.is_special()
                && self.special_output().is_some()
                && self.output_id_for_workspace(workspace) == self.special_output()
        })
    }

    pub(crate) fn exit_special_over(&mut self, id: ViewId) -> bool {
        if !self.special_obscures_view(id) {
            return false;
        }
        self.hide_special_workspace();
        true
    }

    pub(crate) fn special_workspace_named_visible(&self, name: &SpecialName) -> bool {
        self.visible_special
            .zip(self.special_id(name))
            .is_some_and(|(visible, id)| visible.id == id)
    }

    pub(crate) fn special_workspace_is_empty(&self, name: &SpecialName) -> bool {
        let Some(id) = self.special_id(name) else {
            return true;
        };
        self.specials
            .iter()
            .find(|special| special.id == id)
            .is_none_or(|special| Self::record_is_empty(&special.workspace))
    }

    pub(crate) fn special_workspace_output_name(&self) -> Option<&str> {
        let output = self.special_output()?;
        self.outputs
            .iter()
            .find(|candidate| candidate.id == output)
            .map(|output| output.name.as_str())
    }

    pub(crate) fn special_workspace_output(&self) -> Option<(&str, LayoutRect)> {
        let output = self.special_output()?;
        self.outputs
            .iter()
            .find(|candidate| candidate.id == output)
            .map(|output| (output.name.as_str(), output.bounds))
    }

    /// whether this view belongs to any special workspace, shown or not.
    pub(crate) fn special_workspace_contains(&self, id: ViewId) -> bool {
        self.workspace_for_view(id)
            .is_some_and(WorkspaceRef::is_special)
    }

    /// a view assigned to a hidden special must not claim automatic focus
    pub(crate) fn hidden_special_contains(&self, id: ViewId) -> bool {
        self.workspace_for_view(id).is_some_and(|workspace| {
            workspace.is_special() && self.visible_special_ref() != Some(workspace)
        })
    }

    /// assigns an unmapped view to a named special without revealing it
    pub(crate) fn place_unmapped_in_special(&mut self, id: ViewId, name: &SpecialName) -> bool {
        let Some(special) = self.ensure_special(name) else {
            return false;
        };
        self.set_unmapped_workspace(id, WorkspaceRef::Special(special));
        true
    }

    /// every live special workspace, in creation order, with the views it holds
    pub(crate) fn special_workspaces(&self) -> Vec<(SpecialName, Option<&str>, Vec<ViewId>)> {
        self.specials
            .iter()
            .map(|special| {
                let output = (self.visible_special.map(|visible| visible.id) == Some(special.id))
                    .then(|| self.special_workspace_output_name())
                    .flatten();
                (
                    special.name.clone(),
                    output,
                    self.views_in_special(special.id),
                )
            })
            .collect()
    }

    /// the name of the special workspace holding this view, if any
    pub(crate) fn special_name_for_view(&self, id: ViewId) -> Option<&SpecialName> {
        let special = self.workspace_for_view(id)?.special()?;
        self.specials
            .iter()
            .find(|candidate| candidate.id == special)
            .map(|special| &special.name)
    }

    fn views_in_special(&self, id: SpecialId) -> Vec<ViewId> {
        self.views
            .iter()
            .filter(|view| {
                view.workspace == WorkspaceRef::Special(id)
                    && view.lifecycle == ViewLifecycle::Mapped
            })
            .map(|view| view.id)
            .collect()
    }

    fn special_id(&self, name: &SpecialName) -> Option<SpecialId> {
        self.specials
            .iter()
            .find(|special| &special.name == name)
            .map(|special| special.id)
    }

    /// resolves a name to its record, creating one when the bound allows it
    fn ensure_special(&mut self, name: &SpecialName) -> Option<SpecialId> {
        if let Some(id) = self.special_id(name) {
            return Some(id);
        }
        if self.specials.len() >= MAX_SPECIAL_WORKSPACES {
            tracing::warn!(
                name = %name,
                limit = MAX_SPECIAL_WORKSPACES,
                "refusing a special workspace beyond the supported count"
            );
            return None;
        }
        // refuse rather than alias at exhaustion: handles are never reused, so
        // a retained `SlotMemory` naming a retired workspace can never come
        // back matching a different name
        let Some(next) = self.next_special_id.checked_add(1) else {
            tracing::warn!("special workspace handles are exhausted for this session");
            return None;
        };
        let id = SpecialId(self.next_special_id);
        self.next_special_id = next;
        self.specials.push(SpecialWorkspace {
            id,
            name: name.clone(),
            workspace: WorkspaceRecord::new(
                WorkspaceRef::Special(id),
                self.default_layout,
                self.default_master_ratio,
                self.default_master_count,
                self.default_master_position,
                self.scrolling.direction(),
            ),
        });
        Some(id)
    }

    /// applies the set of names the accepted configuration addresses
    pub(crate) fn replace_special_names(&mut self, names: &[SpecialName]) {
        // prune before creating: a session that filled the map with ad-hoc
        // names over IPC must not be able to keep a configured one out of it
        self.configured_names = names.to_vec();
        self.prune_special_workspaces();
        for name in names {
            self.ensure_special(name);
        }
    }

    /// drops every record the configuration no longer names that holds nothing
    /// and is not shown
    fn prune_special_workspaces(&mut self) {
        let visible = self.visible_special.map(|visible| visible.id);
        let configured = std::mem::take(&mut self.configured_names);
        let views = &self.views;
        self.specials.retain(|special| {
            configured.contains(&special.name)
                || Some(special.id) == visible
                || views
                    .iter()
                    .any(|view| view.workspace == WorkspaceRef::Special(special.id))
        });
        self.configured_names = configured;
    }

    fn record_is_empty(workspace: &WorkspaceRecord) -> bool {
        workspace.tiled_order.is_empty() && workspace.floating_stack.is_empty()
    }

    pub(crate) fn toggle_special_workspace(&mut self, name: &SpecialName) -> bool {
        let Some(id) = self.ensure_special(name) else {
            return false;
        };
        if self.visible_special.map(|visible| visible.id) == Some(id) {
            self.hide_special_workspace();
            // hiding is where an ad-hoc name reached over IPC stops being
            // reachable, so an emptied one the configuration never named goes
            // with it rather than holding a slot for the rest of the session
            self.prune_special_workspaces();
            return true;
        }
        let Some(output) = self.host_output() else {
            return false;
        };
        self.show_special_workspace_on(id, output)
    }

    /// shows the special workspace a view already belongs to
    pub(crate) fn reveal_special_workspace(&mut self, workspace: WorkspaceRef) -> bool {
        let Some(id) = workspace.special() else {
            return false;
        };
        if self.visible_special.map(|visible| visible.id) == Some(id) {
            return false;
        }
        let Some(output) = self.host_output() else {
            return false;
        };
        self.show_special_workspace_on(id, output)
    }

    pub(crate) fn move_focused_to_special_workspace(&mut self, name: &SpecialName) -> bool {
        let Some(view) = self.focused() else {
            return false;
        };
        let Some(id) = self.ensure_special(name) else {
            return false;
        };
        let target = WorkspaceRef::Special(id);
        if self.workspace_for_view(view) == Some(target) {
            return false;
        }
        let source = self.workspace_for_view(view);
        let host = (self.visible_special.map(|visible| visible.id) == Some(id))
            .then(|| self.special_output())
            .flatten();
        if !self.move_view_between_workspaces_at(
            view,
            target,
            host.map(super::workspace::WorkspaceOutput::Follow),
            self.carry_group_entry(view, super::workspace::TiledEntry::Default),
            super::workspace::FloatingMigration::Translate,
        ) {
            return false;
        }
        if host.is_some() {
            self.remember_focus(target, view);
            self.reveal_view(view);
        } else if let Some(source) = source {
            self.repair_workspace_focus(source);
        }
        true
    }

    fn host_output(&self) -> Option<OutputId> {
        self.selected_output
            .or_else(|| self.outputs.first().map(|output| output.id))
    }

    pub(super) fn show_special_workspace_on(&mut self, id: SpecialId, output: OutputId) -> bool {
        if self.overview_open() {
            tracing::debug!("special workspace reveal refused while overview is open");
            return false;
        }
        let Some(bounds) = self
            .outputs
            .iter()
            .find(|candidate| candidate.id == output)
            .map(|output| output.bounds_for_workspace(WorkspaceRef::Special(id)))
        else {
            return false;
        };
        if self.visible_special.map(|visible| visible.id) == Some(id)
            && self.special_output() == Some(output)
        {
            return false;
        }
        let workspace = WorkspaceRef::Special(id);
        let previous_bounds = self
            .workspace(workspace)
            .and_then(|workspace| workspace.last_bounds);
        for view in self
            .views
            .iter_mut()
            .filter(|view| view.workspace == workspace)
        {
            let (Some(previous), Some(geometry)) = (previous_bounds, view.floating_geometry) else {
                continue;
            };
            let translated =
                LayoutRect::new(
                    (
                        bounds.location.0.saturating_add(
                            geometry.location.0.saturating_sub(previous.location.0),
                        ),
                        bounds.location.1.saturating_add(
                            geometry.location.1.saturating_sub(previous.location.1),
                        ),
                    ),
                    geometry.size,
                );
            view.floating_geometry = Some(super::floating::clamp_recoverable(translated, bounds));
        }
        // showing a second one hides the first, so the previously shown views
        // leave the scene in the same turn the incoming ones enter it
        let displaced = self
            .visible_special
            .map(|visible| visible.id)
            .filter(|previous| *previous != id);
        self.visible_special = Some(VisibleSpecial { id, output });
        self.selected_output = Some(output);
        if let Some(workspace) = self.workspace_mut(workspace) {
            workspace.last_bounds = Some(bounds);
        }
        if let Some(displaced) = displaced {
            self.retile_workspace(WorkspaceRef::Special(displaced));
        }
        self.retile_workspace(workspace);
        self.repair_workspace_focus(workspace);
        true
    }

    pub(crate) fn hide_special_workspace(&mut self) {
        self.visible_special = None;
        if let Some(workspace) = self.selected_workspace_id() {
            self.repair_workspace_focus(workspace);
        }
    }

    /// hides the shown special workspace once its final view leaves, and drops
    /// every emptied record the configuration no longer names
    pub(super) fn retire_empty_special_workspaces(&mut self) {
        if let Some(visible) = self.visible_special
            && self
                .workspace(WorkspaceRef::Special(visible.id))
                .is_none_or(Self::record_is_empty)
        {
            self.hide_special_workspace();
        }
        self.prune_special_workspaces();
    }

    pub(super) fn repair_special_output(&mut self) {
        let Some(visible) = self.visible_special else {
            return;
        };
        if self
            .outputs
            .iter()
            .any(|output| output.id == visible.output)
        {
            return;
        }
        let replacement = self
            .selected_output
            .filter(|selected| self.outputs.iter().any(|output| output.id == *selected))
            .or_else(|| self.outputs.first().map(|output| output.id));
        if let Some(output) = replacement {
            self.show_special_workspace_on(visible.id, output);
        } else {
            self.hide_special_workspace();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desktop::{Direction, OutputDescriptor},
        layout::{LayoutKind, LayoutRect},
    };

    fn desktop() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        desktop
    }

    #[test]
    fn special_layout_ignores_panel_reservations_through_rehosting_and_output_resize() {
        let mut desktop = desktop();
        let base = desktop.create_view(false).expect("numbered view");
        assert!(desktop.map_view(base));
        let panel = LayoutRect::new((0, 40), (800, 560));
        assert!(desktop.set_output_work_areas(&[("left".to_owned(), panel)]));
        assert_eq!(desktop.target(base), Some(panel));
        assert!(desktop.toggle_special_workspace(&SpecialName::default()));
        let special = desktop.create_view(false).expect("special view");
        assert!(desktop.map_view(special));
        assert_eq!(desktop.target(special), desktop.output_bounds("left"));

        for area in [LayoutRect::new((0, 80), (800, 520)), panel] {
            assert!(desktop.set_output_work_areas(&[("left".to_owned(), area)]));
            assert_eq!(desktop.target(base), Some(area));
            assert_eq!(desktop.target(special), desktop.output_bounds("left"));
        }
        desktop.hide_special_workspace();
        let incoming = desktop.create_view(false).expect("incoming view");
        assert!(desktop.map_view(incoming));
        assert!(desktop.move_focused_to_special_workspace(&SpecialName::default()));
        assert_eq!(desktop.target(incoming).expect("hidden tile").location.1, 0);
        assert!(desktop.toggle_special_workspace(&SpecialName::default()));
        for id in [special, incoming] {
            let target = desktop.target(id).expect("special tile");
            assert_eq!(target.location.1, 0);
            assert_eq!(target.size.1, 600);
        }
        assert!(desktop.focus_output(Direction::Right));
        for id in [special, incoming] {
            assert_eq!(desktop.target(id).expect("rehosted tile").size.1, 700);
        }
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1200, 900))),
        ]);
        for id in [special, incoming] {
            assert_eq!(desktop.target(id).expect("resized tile").size.1, 900);
        }
    }

    #[test]
    fn floating_special_windows_open_and_maximize_against_the_full_output() {
        let mut desktop = desktop();
        let panel = LayoutRect::new((0, 40), (800, 560));
        assert!(desktop.set_output_work_areas(&[("left".to_owned(), panel)]));
        assert!(desktop.toggle_special_workspace(&SpecialName::default()));
        let floating = desktop.create_view(true).expect("floating special view");
        assert!(desktop.map_view(floating));
        assert_eq!(
            desktop.target(floating),
            Some(LayoutRect::new((80, 60), (640, 480))),
        );
        assert!(desktop.set_maximized(floating, true));
        assert_eq!(desktop.target(floating), desktop.output_bounds("left"));
        assert!(desktop.set_output_work_areas(&[]));
        assert_eq!(desktop.target(floating), desktop.output_bounds("left"));
    }

    #[test]
    fn visible_special_workspace_owns_new_windows_and_overlays_numbered_views() {
        let mut desktop = desktop();
        let base = desktop.create_view(false).expect("base view");
        assert!(desktop.map_view(base));
        assert!(desktop.toggle_special_workspace(&SpecialName::default()));

        let special = desktop.create_view(false).expect("special view");
        assert!(desktop.map_view(special));
        assert!(desktop.special_workspace_contains(special));
        assert!(desktop.is_visible(base));
        assert!(desktop.is_visible(special));
        assert_eq!(
            desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
            [special, base]
        );

        assert!(desktop.toggle_special_workspace(&SpecialName::default()));
        assert!(!desktop.special_workspace_visible());
        assert!(!desktop.is_visible(special));
        assert_eq!(desktop.focused(), Some(base));
    }

    #[test]
    fn named_special_workspace_reports_live_occupancy_and_visibility() {
        let mut desktop = desktop();
        let notes = named("notes");
        assert!(desktop.special_workspace_is_empty(&notes));
        assert!(!desktop.special_workspace_named_visible(&notes));

        assert!(desktop.toggle_special_workspace(&notes));
        assert!(desktop.special_workspace_is_empty(&notes));
        assert!(desktop.special_workspace_named_visible(&notes));

        let view = desktop.create_view(false).expect("notes view");
        assert!(desktop.map_view(view));
        assert!(!desktop.special_workspace_is_empty(&notes));
        assert!(desktop.set_minimized(view, true));
        assert!(!desktop.special_workspace_is_empty(&notes));
        assert!(desktop.set_minimized(view, false));

        assert!(desktop.toggle_special_workspace(&notes));
        assert!(!desktop.special_workspace_named_visible(&notes));
        assert!(!desktop.special_workspace_is_empty(&notes));

        assert!(desktop.unmap_view(view));
        assert!(desktop.special_workspace_is_empty(&notes));
    }

    #[test]
    fn hidden_special_workspace_persists_and_auto_hides_after_its_final_unmap() {
        let mut desktop = desktop();
        let base = desktop.create_view(false).expect("base view");
        assert!(desktop.map_view(base));
        let moved = desktop.create_view(false).expect("moved view");
        assert!(desktop.map_view(moved));
        assert!(desktop.move_focused_to_special_workspace(&SpecialName::default()));
        assert!(!desktop.special_workspace_visible());
        assert!(desktop.special_workspace_contains(moved));

        assert!(desktop.toggle_special_workspace(&SpecialName::default()));
        assert_eq!(desktop.focused(), Some(moved));
        assert!(desktop.set_layout(LayoutKind::Monocle));
        assert_eq!(desktop.layout_for_view(moved), Some(LayoutKind::Monocle));
        assert!(desktop.unmap_view(moved));
        assert!(!desktop.special_workspace_visible());
    }

    #[test]
    fn urgent_special_view_does_not_mark_numbered_workspace() {
        let mut desktop = desktop();
        let base = desktop.create_view(false).expect("base view");
        assert!(desktop.map_view(base));
        let special = desktop.create_view(false).expect("special view");
        assert!(desktop.map_view(special));
        assert!(desktop.move_focused_to_special_workspace(&named("notes")));
        assert!(desktop.set_urgent(special));
        assert!(desktop.special_workspace_contains(special));
        assert!(
            !desktop
                .workspace_snapshot(1, None)
                .expect("workspace")
                .expect("one")
                .urgent
        );
    }

    #[test]
    fn explicit_output_focus_rehosts_special_workspace_and_remembered_float_geometry() {
        let mut desktop = desktop();
        assert!(desktop.toggle_special_workspace(&SpecialName::default()));
        let floating = desktop.create_view(true).expect("floating view");
        assert!(desktop.map_view(floating));
        assert_eq!(desktop.output_name_for_view(floating), Some("left"));

        assert!(desktop.focus_output(Direction::Right));
        assert_eq!(desktop.output_name_for_view(floating), Some("right"));
        let target = desktop.target(floating).expect("floating target");
        assert!(target.location.0 >= 800);
        assert!(target.location.1 >= 0);
    }

    fn named(name: &str) -> SpecialName {
        SpecialName::parse(name).expect("name should be a plain identifier")
    }

    #[test]
    fn two_named_special_workspaces_hold_separate_windows_and_show_one_at_a_time() {
        let mut desktop = desktop();
        let base = desktop.create_view(false).expect("base view");
        assert!(desktop.map_view(base));

        let music = desktop.create_view(false).expect("music view");
        assert!(desktop.map_view(music));
        assert!(desktop.move_focused_to_special_workspace(&named("music")));
        let notes = desktop.create_view(false).expect("notes view");
        assert!(desktop.map_view(notes));
        assert!(desktop.move_focused_to_special_workspace(&named("notes")));

        // two names are two memberships: neither window is visible while both
        // overlays are hidden, and neither has an output
        assert!(!desktop.is_visible(music));
        assert!(!desktop.is_visible(notes));
        assert_eq!(desktop.output_name_for_view(music), None);

        assert!(desktop.toggle_special_workspace(&named("music")));
        assert!(desktop.is_visible(music));
        assert!(!desktop.is_visible(notes));
        assert_eq!(desktop.output_name_for_view(music), Some("left"));

        // showing the second hides the first in the same turn
        assert!(desktop.toggle_special_workspace(&named("notes")));
        assert!(!desktop.is_visible(music));
        assert!(desktop.is_visible(notes));
        assert_eq!(desktop.output_name_for_view(music), None);

        assert!(desktop.toggle_special_workspace(&named("notes")));
        assert!(!desktop.special_workspace_visible());
        assert!(desktop.is_visible(base));
        assert_eq!(desktop.focused(), Some(base));
    }

    #[test]
    fn a_reload_retires_an_emptied_unnamed_workspace_without_orphaning_windows() {
        let mut desktop = desktop();
        let kept = desktop.create_view(false).expect("kept view");
        assert!(desktop.map_view(kept));
        assert!(desktop.move_focused_to_special_workspace(&named("music")));

        desktop.replace_special_names(&[named("notes")]);
        assert!(desktop.special_workspace_contains(kept));
        assert_eq!(
            desktop
                .special_workspaces()
                .into_iter()
                .map(|(name, _, _)| name)
                .collect::<Vec<_>>(),
            [named("music"), named("notes")]
        );

        assert!(desktop.unmap_view(kept));
        assert_eq!(
            desktop
                .special_workspaces()
                .into_iter()
                .map(|(name, _, _)| name)
                .collect::<Vec<_>>(),
            [named("music"), named("notes")]
        );
        assert!(desktop.map_view(kept));
        assert!(desktop.special_workspace_contains(kept));

        assert!(desktop.remove_view(kept));
        assert_eq!(
            desktop
                .special_workspaces()
                .into_iter()
                .map(|(name, _, _)| name)
                .collect::<Vec<_>>(),
            [named("notes")]
        );
    }

    #[test]
    fn the_special_workspace_count_is_bounded() {
        let mut desktop = desktop();
        for index in 0..MAX_SPECIAL_WORKSPACES * 2 {
            let name = named(&format!("s{index}"));
            desktop.replace_special_names(std::slice::from_ref(&name));
            assert!(desktop.special_workspaces().len() <= MAX_SPECIAL_WORKSPACES);
        }
    }

    #[test]
    fn workspace_change_hides_only_on_a_changed_host_and_preserves_members() {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/special-navigation.lua"),
            b"sweets.special({ hide_on_workspace_change = true })",
        )
        .expect("special navigation config");
        for mode in [
            sweets_config::WorkspaceMode::Shared,
            sweets_config::WorkspaceMode::PerMonitor,
        ] {
            let mut desktop = desktop();
            desktop.replace_workspace_mode(mode);
            desktop.replace_workspace_count(4);
            desktop.replace_special_config(config.special());
            let name = SpecialName::default();
            let numbered = desktop.create_view(false).expect("numbered view");
            assert!(desktop.map_view(numbered));
            assert!(desktop.toggle_special_workspace(&name));
            let member = desktop.create_view(false).expect("special view");
            assert!(desktop.map_view(member));
            let current = desktop.workspace_on_output("left").expect("host workspace");
            assert!(!desktop.switch_workspace(current));
            assert!(desktop.special_workspace_visible());
            assert!(
                !desktop.switch_workspace(
                    super::super::WorkspaceId::from_number(5).expect("workspace")
                )
            );
            assert!(desktop.special_workspace_visible());
            assert!(desktop.select_output_at((900.0, 100.0)));
            assert!(
                desktop.switch_workspace(
                    super::super::WorkspaceId::from_number(3).expect("workspace")
                )
            );
            assert!(desktop.special_workspace_visible());
            assert!(desktop.select_output_at((100.0, 100.0)));
            assert!(!desktop.swap_workspace_with_adjacent_output(Direction::Right));
            assert!(desktop.special_workspace_visible());
            let target = desktop
                .relative_workspace(super::super::CycleDirection::Next, true, false)
                .expect("next workspace");
            assert!(desktop.switch_workspace(target));
            assert!(!desktop.special_workspace_visible());
            assert!(desktop.toggle_special_workspace(&name));
            assert!(desktop.is_visible(member));
            assert_eq!(desktop.focused(), Some(member));
            assert_eq!(desktop.special_workspaces()[0].2, vec![member]);
        }
    }

    #[test]
    fn visible_special_workspace_does_not_block_another_output() {
        let mut desktop = desktop();
        let left = desktop.create_view(false).expect("left view");
        assert!(desktop.map_view(left));
        assert!(desktop.select_output_at((900.0, 100.0)));
        let right = desktop.create_view(false).expect("right view");
        assert!(desktop.map_view(right));
        assert!(desktop.select_output_at((100.0, 100.0)));
        assert!(desktop.toggle_special_workspace(&SpecialName::default()));
        let special = desktop.create_view(false).expect("special view");
        assert!(desktop.map_view(special));

        assert!(desktop.select_output_at((900.0, 100.0)));
        assert!(desktop.special_workspace_visible());
        assert!(!desktop.special_workspace_active());
        assert_eq!(desktop.special_workspace_output_name(), Some("left"));
        assert_eq!(desktop.focused(), Some(right));
        assert!(desktop.is_visible(special));
        assert!(desktop.is_visible(right));

        let opened = desktop.create_view(false).expect("new right view");
        assert!(desktop.map_view(opened));
        assert!(!desktop.special_workspace_contains(opened));
        assert_eq!(desktop.output_name_for_view(opened), Some("right"));

        assert!(desktop.select_output_at((100.0, 100.0)));
        assert!(desktop.special_workspace_active());
        assert_eq!(desktop.focused(), Some(special));
    }
}
