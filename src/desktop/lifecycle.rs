#[cfg(test)]
use super::WorkspaceId;
use super::{
    DesktopState, ViewId, ViewLifecycle, ViewMode, ViewPresentation, ViewRecord, WorkspaceRef,
    floating,
};
use crate::layout::LayoutRect;

#[derive(Clone, Copy)]
pub(super) struct CloseReflow {
    focus_successor: Option<ViewId>,
}

impl DesktopState {
    pub(crate) fn create_view(&mut self, floating: bool) -> Option<ViewId> {
        self.create_view_on_workspace_ref(floating, self.active_workspace_id())
    }

    #[cfg(test)]
    pub(crate) fn create_view_on_workspace(
        &mut self,
        floating: bool,
        workspace: WorkspaceId,
    ) -> Option<ViewId> {
        self.create_view_on_workspace_ref(floating, workspace.into())
    }

    pub(crate) fn create_view_on_workspace_ref(
        &mut self,
        floating: bool,
        workspace: WorkspaceRef,
    ) -> Option<ViewId> {
        let next = self.next_view_id.checked_add(1)?;
        let id = ViewId(self.next_view_id);
        self.next_view_id = next;
        let mode = if floating {
            ViewMode::Floating
        } else {
            ViewMode::Tiled
        };
        let floating_geometry = floating
            .then(|| {
                self.bounds_for_workspace(workspace)
                    .map(floating::initial_geometry)
            })
            .flatten();
        self.views.push(ViewRecord {
            id,
            parent: None,
            keyboard_layout: 0,
            workspace,
            lifecycle: ViewLifecycle::Unmapped,
            closing: None,
            mode,
            presentation: ViewPresentation::Normal,
            minimized: false,
            target: None,
            tab_reservation: Default::default(),
            floating_geometry,
            stack_weight: super::resize::DEFAULT_STACK_WEIGHT,
            grid_weight: super::resize::DEFAULT_STACK_WEIGHT,
            urgent: None,
            focus_mark: None,
            floating_raise: 0,
            borderless: false,
            rule_border_width: None,
            size_hints: super::WindowSizeHints::default(),
            rule_size_bounds: super::RuleSizeBounds::default(),
            keep_aspect_ratio: false,
            stacking: super::StackingClass::Normal,
            stacking_override: None,
            auto_focus_on_map: true,
            pin: None,
            slot_memories: Vec::new(),
            group: None,
            opening_group: None,
            column: None,
            column_width: super::scrolling::ColumnWidthState::default(),
            column_weight: super::resize::DEFAULT_STACK_WEIGHT,
        });
        Some(id)
    }

    pub(crate) fn remove_view(&mut self, id: ViewId) -> bool {
        self.forget_scratchpad_view(id);
        self.clear_tiled_move_visual(id);
        self.clear_move_overlay(id);
        let Some(index) = self.views.iter().position(|view| view.id == id) else {
            return false;
        };
        let view = self.views.remove(index);
        for child in &mut self.views {
            if child.parent == Some(id) {
                child.parent = None;
            }
        }
        self.forget_pending_focus(id);
        self.minimized_order.retain(|candidate| *candidate != id);
        self.finish_view_removal(view.workspace, id, view.closing);
        view.lifecycle == ViewLifecycle::Mapped
    }

    #[cfg(test)]
    pub(crate) fn map_view(&mut self, id: ViewId) -> bool {
        self.map_view_with_focus(id, true)
    }

    #[cfg(test)]
    pub(crate) fn map_view_with_focus(&mut self, id: ViewId, focus_new: bool) -> bool {
        self.map_view_with_policy(id, focus_new, Default::default())
    }

    pub(crate) fn map_view_with_policy(
        &mut self,
        id: ViewId,
        focus_new: bool,
        cover_exit: sweets_config::ExitCoverOnOpen,
    ) -> bool {
        let group_index = self.admit_opening_group(id);
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.lifecycle == ViewLifecycle::Mapped {
            return false;
        }
        view.lifecycle = ViewLifecycle::Mapped;
        view.closing = None;
        let workspace = view.workspace;
        let mode = view.mode;
        let minimized = view.minimized;
        let covering = matches!(
            view.presentation,
            ViewPresentation::Maximized | ViewPresentation::Fullscreen
        );

        let insertion_index = if mode == ViewMode::Tiled {
            group_index
                .or_else(|| self.scrolling_insertion_index(workspace))
                .or_else(|| self.new_tiled_insertion_index(workspace))
        } else {
            None
        };
        if let Some(record) = self.workspace_mut(workspace) {
            match mode {
                ViewMode::Tiled => {
                    let end = record.tiled_order.len();
                    record
                        .tiled_order
                        .insert(insertion_index.unwrap_or(end).min(end), id);
                }
                ViewMode::Floating => record.floating_stack.push(id),
            }
        }
        if mode == ViewMode::Floating {
            self.raise_floating(workspace, id);
        }
        self.refresh_special_selection(workspace);
        if covering && !minimized && self.special_allows_view(id) {
            self.normalize_other_covers(workspace, id);
        }
        if focus_new
            && self.scratchpad_cover_obscuring(id).is_none()
            && (!workspace.is_scratchpad() || self.output_id_for_workspace(workspace).is_some())
            && !minimized
            && self.special_allows_view(id)
            && self.special_parent_is_shown(id)
            && self.cover_for_workspace(workspace).is_none_or(|cover| {
                cover == id || self.exit_cover_for_opening(id, cover, cover_exit)
            })
        {
            self.remember_focus(workspace, id);
            if let Some(output) = self.output_id_for_workspace(workspace) {
                self.set_selected_output(Some(output));
            }
        } else {
            self.repair_workspace_focus(workspace);
        }
        self.retile_workspace(workspace);
        if focus_new && !minimized && self.focused() == Some(id) {
            self.reveal_view(id);
        }
        true
    }

    /// raw order index, retaining minimized entries ahead of the new view
    pub(super) fn new_tiled_insertion_index(&self, workspace: WorkspaceRef) -> Option<usize> {
        let record = self.workspace(workspace)?;
        let index = match self.new_window {
            sweets_config::NewWindowPlacement::Master => 0,
            sweets_config::NewWindowPlacement::Stack => record.tiled_order.len(),
            sweets_config::NewWindowPlacement::StackTop => {
                let projection = self.tiled_projection(workspace);
                projection.insertion_index(self.master_area_len(workspace, projection.len()))
            }
            sweets_config::NewWindowPlacement::AfterFocused => record
                .focused
                .filter(|id| self.is_normal_tiled_participant(*id))
                .and_then(|id| self.tiled_projection(workspace).span_for(id))
                .map_or(record.tiled_order.len(), |(_, end)| end + 1),
        };
        Some(index)
    }

    pub(crate) fn unmap_view(&mut self, id: ViewId) -> bool {
        self.forget_scratchpad_view(id);
        self.clear_tiled_move_visual(id);
        self.clear_move_overlay(id);
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.lifecycle == ViewLifecycle::Unmapped {
            return false;
        }
        view.lifecycle = ViewLifecycle::Unmapped;
        let closing = view.closing.take();
        view.urgent = None;
        if view.mode == ViewMode::Floating
            && view.presentation == ViewPresentation::Normal
            && !view.minimized
        {
            view.floating_geometry = view.target;
        }
        if view.presentation != ViewPresentation::Normal {
            view.pin = None;
        }
        view.presentation = ViewPresentation::Normal;
        view.minimized = false;
        view.target = None;
        // Membership leaves at unmap; the shell may stage its retained opening placement again.
        view.column = None;
        view.group = None;
        view.opening_group = None;
        let workspace = view.workspace;

        self.minimized_order.retain(|candidate| *candidate != id);
        self.finish_view_removal(workspace, id, closing);
        true
    }

    fn finish_view_removal(
        &mut self,
        workspace: WorkspaceRef,
        id: ViewId,
        closing: Option<CloseReflow>,
    ) {
        let preferred = closing
            .and_then(|close| close.focus_successor)
            .filter(|_| self.selected_workspace_id() == Some(workspace))
            .filter(|_| {
                self.workspace(workspace)
                    .is_some_and(|record| record.focused == Some(id))
            });
        self.remove_from_workspace(workspace, id);
        self.repair_workspace_focus_preferring(workspace, preferred);
        self.retile_workspace(workspace);
        if workspace.is_special() {
            self.retire_empty_special_workspaces();
        }
    }

    pub(crate) fn begin_close_reflow(&mut self, id: ViewId) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        let normal = view.presentation == ViewPresentation::Normal;
        let covering = matches!(
            view.presentation,
            ViewPresentation::Maximized | ViewPresentation::Fullscreen
        );
        if view.lifecycle != ViewLifecycle::Mapped
            || view.closing.is_some()
            || view.minimized
            || (!normal && !covering)
        {
            return false;
        }

        view.closing = Some(CloseReflow {
            focus_successor: None,
        });
        let grouped = view.group.take().is_some();
        let workspace = view.workspace;
        // A closing member is no longer part of the run. Removing its order
        // entry now keeps the two surviving sides contiguous during reflow.
        // The outgoing presentation already owns its former stacking rank.
        if grouped && let Some(record) = self.workspace_mut(workspace) {
            record.tiled_order.retain(|candidate| *candidate != id);
        }
        self.retile_workspace(workspace);
        true
    }

    pub(crate) fn prepare_close_focus(&mut self, id: ViewId, preferred: Option<ViewId>) {
        let Some(workspace) = self.workspace_for_view(id) else {
            return;
        };
        // focus stays until unmap, but a strip scrolls now so the close round
        // animates the camera and the unmap has nothing left to move
        if !self
            .workspace(workspace)
            .is_some_and(|record| record.focused == Some(id))
        {
            return;
        }
        if let Some(successor) = self.eligible_close_successor(workspace, preferred) {
            // The pointer already hits this slot, so a reveal could move it away.
            if let Some(close) = self
                .views
                .iter_mut()
                .find(|view| view.id == id)
                .and_then(|view| view.closing.as_mut())
            {
                close.focus_successor = Some(successor);
            }
        } else if let Some(successor) = self.most_recent_focusable(workspace, Some(id)) {
            self.reveal_view(successor);
        }
    }

    /// true means `repair_focus` would change nothing. A shown special
    /// workspace always takes the full repair, which also settles its family
    pub(crate) fn focus_is_settled(&self) -> bool {
        let Some(workspace) = self.selected_workspace_id() else {
            return true;
        };
        if self.visible_special.is_some() {
            return false;
        }
        let focused = self
            .workspace(workspace)
            .and_then(|workspace| workspace.focused);
        let settled = match (self.cover_for_workspace(workspace), focused) {
            (Some(cover), focused) => focused == Some(cover),
            (None, Some(focused)) => self.is_focusable(focused),
            (None, None) => self.most_recent_focusable(workspace, None).is_none(),
        };
        settled && !focused.is_some_and(|id| self.is_urgent(id))
    }

    pub(crate) fn repair_focus(&mut self) {
        if let Some(workspace) = self.selected_workspace_id() {
            self.repair_workspace_focus(workspace);
        }
    }

    pub(super) fn remove_from_workspace(&mut self, workspace: WorkspaceRef, id: ViewId) {
        self.clear_tiled_move_visual(id);
        self.clear_move_overlay(id);
        if let Some(workspace) = self.workspace_mut(workspace) {
            workspace.tiled_order.retain(|view| *view != id);
            workspace.floating_stack.retain(|view| *view != id);
            if workspace.focused == Some(id) {
                workspace.focused = None;
            }
        }
    }

    pub(super) fn repair_workspace_focus(&mut self, workspace_id: WorkspaceRef) {
        self.repair_workspace_focus_preferring(workspace_id, None);
    }

    fn repair_workspace_focus_preferring(
        &mut self,
        workspace_id: WorkspaceRef,
        preferred: Option<ViewId>,
    ) {
        self.refresh_special_selection(workspace_id);
        if let Some(cover) = self.cover_for_workspace(workspace_id) {
            if let Some(workspace) = self.workspace_mut(workspace_id) {
                workspace.focused = Some(cover);
            }
            if let Some(view) = self.views.iter_mut().find(|view| view.id == cover) {
                view.urgent = None;
            }
            return;
        }
        let previous = self
            .workspace(workspace_id)
            .and_then(|workspace| workspace.focused);
        let preferred = self.eligible_close_successor(workspace_id, preferred);
        let candidate = previous
            .filter(|id| self.is_focusable(*id))
            .or(preferred)
            .or_else(|| self.most_recent_focusable(workspace_id, None));
        if let Some(id) = preferred.filter(|id| Some(*id) == candidate) {
            self.remember_focus(workspace_id, id);
            return;
        }
        if let Some(workspace) = self.workspace_mut(workspace_id) {
            workspace.focused = candidate;
        }
        if let Some(candidate) = candidate
            && let Some(view) = self.views.iter_mut().find(|view| view.id == candidate)
        {
            view.urgent = None;
        }
        // focus taken away from a window lands on one the user should be able
        // to see; on a strip that may mean scrolling to it
        if let Some(candidate) = candidate.filter(|candidate| previous != Some(*candidate)) {
            self.reveal_view(candidate);
        }
    }

    fn eligible_close_successor(
        &self,
        workspace: WorkspaceRef,
        preferred: Option<ViewId>,
    ) -> Option<ViewId> {
        preferred.filter(|id| {
            self.workspace_for_view(*id) == Some(workspace) && self.participates_in_layout(*id)
        })
    }

    /// window focus repair falls back to, ignoring "excluding"
    fn most_recent_focusable(
        &self,
        workspace_id: WorkspaceRef,
        excluding: Option<ViewId>,
    ) -> Option<ViewId> {
        let workspace = self.workspace(workspace_id)?;
        let candidates = workspace
            .tiled_order
            .iter()
            .chain(workspace.floating_stack.iter())
            .copied()
            .filter(|id| Some(*id) != excluding && self.is_focusable(*id))
            .collect::<Vec<_>>();
        self.most_recent(candidates.into_iter())
    }

    pub(super) fn retile_workspace(&mut self, workspace_id: WorkspaceRef) {
        if let Some((bounds, full_bounds)) = self
            .output_id_for_workspace(workspace_id)
            .and_then(|id| self.outputs.iter().find(|output| output.id == id))
            .map(|output| (output.bounds_for_workspace(workspace_id), output.bounds))
        {
            let defaults = self.configured_workspace_layout(workspace_id, Some(bounds));
            if let Some(workspace) = self.workspace_mut(workspace_id) {
                workspace.last_bounds = Some(bounds);
                workspace.last_full_bounds = Some(full_bounds);
                if !matches!(workspace_id, WorkspaceRef::Scratchpad(_)) {
                    defaults.apply_orientation(workspace);
                }
            }
        }
        self.normalize_groups(workspace_id);
        self.refresh_special_selection(workspace_id);
        let Some(workspace) = self.workspace(workspace_id) else {
            return;
        };
        let projection = self.tiled_projection(workspace_id);
        let floating = workspace
            .floating_stack
            .iter()
            .copied()
            .filter(|id| self.participates_in_layout(*id))
            .collect::<Vec<_>>();
        let bounds = workspace.last_bounds;
        let scrolling = workspace.layout == crate::layout::LayoutKind::Scrolling;
        let fullscreen_target = self.fullscreen_target(workspace_id);
        let maximized_target = self.maximized_target(workspace_id);
        let targets = match bounds {
            Some(bounds) if scrolling => self.scrolling_slots(workspace_id, bounds),
            Some(bounds) => self.tiled_slots(workspace_id, bounds, &projection),
            None => Vec::new(),
        };
        let assignments = projection.assignments(targets, self);

        let lifted = self.tiled_move_visual;
        let moving = self.move_overlay();
        for view in self
            .views
            .iter_mut()
            .filter(|view| view.workspace == workspace_id)
        {
            // The grab keeps its sampled slot reservation and dormant targets.
            if lifted.is_some_and(|visual| {
                visual.view_id == view.id
                    || visual.group.is_some_and(|group| view.group == Some(group))
            }) {
                continue;
            }
            let previous_target = view.target;
            view.target = target_for_view(view, &assignments, &floating, bounds, moving);
            view.tab_reservation = assignments
                .iter()
                .find(|assignment| assignment.view == view.id)
                .map_or_else(Default::default, |assignment| assignment.tab_reservation);
            if view.minimized {
                continue;
            }
            if view.presentation == ViewPresentation::Fullscreen {
                view.target = fullscreen_target.or(previous_target).or(view.target);
            } else if view.presentation == ViewPresentation::Maximized {
                view.target = maximized_target.or(previous_target).or(view.target);
            } else if view.mode == ViewMode::Floating && view.target.is_some() {
                view.floating_geometry = view.target;
            }
        }
    }

    pub(super) fn retile_all(&mut self) {
        self.hide_stale_scratchpads();
        let ids = self
            .workspaces
            .iter()
            .map(|workspace| workspace.id)
            .chain(self.special_refs())
            .chain(self.scratchpad_refs())
            .collect::<Vec<_>>();
        for id in ids {
            self.retile_workspace(id);
        }
    }
}

fn target_for_view(
    view: &ViewRecord,
    tiled: &[super::slots::TiledAssignment],
    floating: &[ViewId],
    bounds: Option<LayoutRect>,
    moving: Option<ViewId>,
) -> Option<LayoutRect> {
    if view.lifecycle != ViewLifecycle::Mapped || view.minimized {
        return None;
    }
    if view.closing.is_some() {
        return view.target;
    }
    if let Some(target) = tiled
        .iter()
        .find_map(|assignment| (assignment.view == view.id).then_some(assignment.target))
    {
        return Some(target);
    }
    if !floating.contains(&view.id) {
        return None;
    }
    if moving == Some(view.id) {
        // grab owns global geometry until the drop resolves its destination
        return view.floating_geometry.or(view.target);
    }
    bounds
        .map(|bounds| {
            floating::clamp_recoverable(
                view.floating_geometry
                    .unwrap_or_else(|| floating::initial_geometry(bounds)),
                bounds,
            )
        })
        .or(view.floating_geometry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_is_settled_only_when_repair_has_nothing_to_do() {
        let mut desktop = DesktopState::default();
        assert!(desktop.focus_is_settled(), "no output");
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        assert!(desktop.focus_is_settled(), "empty workspace");
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        let second = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(first));
        assert!(desktop.map_view(second));
        assert!(desktop.focus_is_settled());

        type Unsettle = fn(&mut DesktopState, ViewId, ViewId);
        let cases: [(&str, Unsettle); 4] = [
            ("lost focus", |desktop, _, _| {
                let workspace = desktop.selected_workspace_id().expect("workspace");
                desktop.workspace_mut(workspace).expect("record").focused = None;
            }),
            ("focus cannot take input", |desktop, _, focused| {
                let view = desktop.views.iter_mut().find(|view| view.id == focused);
                view.expect("view").minimized = true;
            }),
            ("focused view is urgent", |desktop, _, focused| {
                let view = desktop.views.iter_mut().find(|view| view.id == focused);
                view.expect("view").urgent = Some(crate::desktop::UrgencyMark(1));
            }),
            ("cover is not focused", |desktop, other, _| {
                let view = desktop.views.iter_mut().find(|view| view.id == other);
                view.expect("view").presentation = crate::desktop::ViewPresentation::Fullscreen;
            }),
        ];
        for (name, unsettle) in cases {
            let mut desktop = desktop.clone();
            unsettle(&mut desktop, first, second);
            assert!(!desktop.focus_is_settled(), "{name}");
            desktop.repair_focus();
            assert!(desktop.focus_is_settled(), "{name} after repair");
        }
    }

    #[test]
    fn newest_map_becomes_master_and_survivor_reclaims_output() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        let second = desktop.create_view(false).unwrap_or(ViewId(0));

        assert!(desktop.map_view(first));
        assert_eq!(
            desktop.target(first),
            Some(LayoutRect::new((0, 0), (800, 600)))
        );

        assert!(desktop.map_view(second));
        assert_eq!(
            desktop.target(second),
            Some(LayoutRect::new((0, 0), (400, 600)))
        );
        assert_eq!(
            desktop.target(first),
            Some(LayoutRect::new((400, 0), (400, 600)))
        );
        assert_eq!(desktop.focused(), Some(second));

        assert!(desktop.unmap_view(second));
        assert_eq!(
            desktop.target(first),
            Some(LayoutRect::new((0, 0), (800, 600)))
        );
        assert_eq!(desktop.focused(), Some(first));
    }

    #[test]
    fn stack_placement_keeps_the_existing_master() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        assert!(desktop.replace_new_window(sweets_config::NewWindowPlacement::Stack));
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        let second = desktop.create_view(false).unwrap_or(ViewId(0));

        assert!(desktop.map_view(first));
        assert_eq!(
            desktop.initial_target(second),
            Some(LayoutRect::new((400, 0), (400, 600)))
        );
        assert!(desktop.map_view(second));
        assert_eq!(
            desktop.target(first),
            Some(LayoutRect::new((0, 0), (400, 600)))
        );
        assert_eq!(
            desktop.target(second),
            Some(LayoutRect::new((400, 0), (400, 600)))
        );
        assert_eq!(desktop.focused(), Some(second));
    }

    #[test]
    fn after_focused_inserts_after_the_target_workspaces_focused_tile() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        assert!(desktop.replace_new_window(sweets_config::NewWindowPlacement::AfterFocused));
        assert!(desktop.set_layout(crate::layout::LayoutKind::Columns));
        let views = (0..3)
            .map(|_| {
                let id = desktop.create_view(false).unwrap_or(ViewId(0));
                assert!(desktop.map_view(id));
                id
            })
            .collect::<Vec<_>>();
        assert!(desktop.focus(views[1]));
        let next = desktop.create_view(false).unwrap_or(ViewId(0));
        let preview = desktop.initial_target(next);
        assert!(desktop.map_view(next));
        assert_eq!(
            desktop.tiled_order(),
            vec![views[0], views[1], next, views[2]]
        );
        assert_eq!(desktop.target(next), preview);
    }

    #[test]
    fn after_focused_appends_when_focus_is_floating() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        assert!(desktop.replace_new_window(sweets_config::NewWindowPlacement::AfterFocused));
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        let second = desktop.create_view(false).unwrap_or(ViewId(0));
        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        for id in [first, second, floating] {
            assert!(desktop.map_view(id));
        }
        let next = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(next));
        assert_eq!(desktop.tiled_order(), vec![first, second, next]);
    }

    #[test]
    fn after_focused_keeps_a_minimized_neighbour_in_raw_order() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        assert!(desktop.replace_new_window(sweets_config::NewWindowPlacement::AfterFocused));
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        let second = desktop.create_view(false).unwrap_or(ViewId(0));
        let dormant = desktop.create_view(false).unwrap_or(ViewId(0));
        for id in [first, second, dormant] {
            assert!(desktop.map_view(id));
        }
        assert!(desktop.set_minimized(dormant, true));
        assert_eq!(desktop.focused(), Some(second));
        let next = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(next));
        let workspace = desktop.active_workspace_id();
        assert_eq!(
            desktop
                .workspace(workspace)
                .unwrap_or_else(|| panic!("active workspace exists"))
                .tiled_order,
            vec![first, second, next, dormant]
        );
    }

    #[test]
    fn after_focused_uses_the_destination_workspaces_focus() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        assert!(desktop.replace_new_window(sweets_config::NewWindowPlacement::AfterFocused));
        let other = WorkspaceId::from_number(2).unwrap_or_else(|| panic!("workspace 2 is valid"));
        let first = desktop
            .create_view_on_workspace(false, other)
            .unwrap_or(ViewId(0));
        let second = desktop
            .create_view_on_workspace(false, other)
            .unwrap_or(ViewId(0));
        assert!(desktop.map_view(first));
        assert!(desktop.map_view_with_focus(second, false));
        let next = desktop
            .create_view_on_workspace(false, other)
            .unwrap_or(ViewId(0));
        assert!(desktop.map_view_with_focus(next, false));
        assert_eq!(
            desktop
                .workspace(other.into())
                .unwrap_or_else(|| panic!("destination workspace exists"))
                .tiled_order,
            vec![first, next, second]
        );
    }

    #[test]
    fn close_reflow_keeps_outgoing_target_until_final_unmap() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        let survivor = desktop.create_view(false).unwrap_or(ViewId(0));
        let closing = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(survivor));
        assert!(desktop.map_view(closing));
        let closing_target = desktop.target(closing);

        assert!(desktop.begin_close_reflow(closing));
        assert_eq!(desktop.target(closing), closing_target);
        assert_eq!(
            desktop.target(survivor),
            Some(LayoutRect::new((0, 0), (800, 600)))
        );
        assert!(desktop.is_visible(closing));
        assert!(
            desktop
                .stacking_top_to_bottom()
                .any(|candidate| candidate == closing)
        );

        assert!(desktop.unmap_view(closing));
        assert_eq!(desktop.target(closing), None);
        assert!(!desktop.is_visible(closing));
    }

    #[test]
    fn floating_close_reflow_keeps_exact_target_without_retiling_survivor() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        let survivor = desktop.create_view(false).unwrap_or(ViewId(0));
        let closing = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(survivor));
        assert!(desktop.map_view(closing));
        assert!(desktop.set_view_floating(closing, true, (320, 240)));
        let survivor_target = desktop.target(survivor);
        let closing_target = desktop.target(closing);

        assert!(desktop.begin_close_reflow(closing));
        assert_eq!(desktop.target(closing), closing_target);
        assert_eq!(desktop.target(survivor), survivor_target);
        assert!(desktop.is_visible(closing));

        assert!(desktop.unmap_view(closing));
        assert_eq!(desktop.target(closing), None);
        assert!(!desktop.is_visible(closing));
    }

    #[test]
    fn cover_close_reflow_holds_maximized_and_fullscreen_presentations() {
        for fullscreen in [false, true] {
            let mut desktop = DesktopState::default();
            let output = LayoutRect::new((0, 0), (800, 600));
            desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test("test", output)]);
            let survivor = desktop.create_view(false).unwrap_or(ViewId(0));
            let closing = desktop.create_view(false).unwrap_or(ViewId(0));
            assert!(desktop.map_view(survivor));
            assert!(desktop.map_view(closing));

            if fullscreen {
                assert!(desktop.set_fullscreen(closing, None, true));
            } else {
                assert!(desktop.set_maximized(closing, true));
            }
            let cover_target = desktop.target(closing);
            assert!(!desktop.is_visible(survivor));

            assert!(desktop.begin_close_reflow(closing));
            assert_eq!(desktop.target(closing), cover_target);
            assert_eq!(desktop.target(survivor), Some(output));
            assert!(desktop.is_visible(closing));
            assert!(desktop.is_visible(survivor));

            assert!(desktop.unmap_view(closing));
            assert_eq!(desktop.target(closing), None);
            assert_eq!(desktop.target(survivor), Some(output));
        }
    }

    #[test]
    fn mapped_without_focus_history_still_participates_in_stacking() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        let view = desktop.create_view(false).unwrap_or(ViewId(0));

        assert!(desktop.map_view_with_focus(view, false));
        assert_eq!(desktop.focused(), Some(view));
        assert_eq!(desktop.stacking_top_to_bottom().collect::<Vec<_>>(), [view]);
    }
}
