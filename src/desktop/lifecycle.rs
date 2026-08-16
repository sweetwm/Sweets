#[cfg(test)]
use super::WorkspaceId;
use super::{
    DesktopState, ViewId, ViewLifecycle, ViewMode, ViewPresentation, ViewRecord, WorkspaceRef,
    floating,
};
use crate::{layout, layout::LayoutRect};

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
            workspace,
            lifecycle: ViewLifecycle::Unmapped,
            closing: false,
            mode,
            presentation: ViewPresentation::Normal,
            minimized: false,
            target: None,
            floating_geometry,
            stack_weight: super::resize::DEFAULT_STACK_WEIGHT,
            grid_weight: super::resize::DEFAULT_STACK_WEIGHT,
            urgent: false,
            borderless: false,
            size_hints: super::WindowSizeHints::default(),
            stacking: super::StackingClass::Normal,
            auto_focus_on_map: true,
        });
        Some(id)
    }

    pub(crate) fn remove_view(&mut self, id: ViewId) -> bool {
        self.clear_tiled_move_visual(id);
        self.clear_move_overlay(id);
        let Some(index) = self.views.iter().position(|view| view.id == id) else {
            return false;
        };
        let view = self.views.remove(index);
        self.minimized_order.retain(|candidate| *candidate != id);
        self.remove_from_workspace(view.workspace, id);
        self.repair_workspace_focus(view.workspace);
        self.retile_workspace(view.workspace);
        if view.workspace.is_special() {
            self.hide_empty_special_workspace();
        }
        view.lifecycle == ViewLifecycle::Mapped
    }

    #[cfg(test)]
    pub(crate) fn map_view(&mut self, id: ViewId) -> bool {
        self.map_view_with_focus(id, true)
    }

    pub(crate) fn map_view_with_focus(&mut self, id: ViewId, focus_new: bool) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.lifecycle == ViewLifecycle::Mapped {
            return false;
        }
        view.lifecycle = ViewLifecycle::Mapped;
        view.closing = false;
        let workspace = view.workspace;
        let mode = view.mode;
        let minimized = view.minimized;
        let covering = matches!(
            view.presentation,
            ViewPresentation::Maximized | ViewPresentation::Fullscreen
        );

        if covering && !minimized {
            self.normalize_other_covers(workspace, id);
        }

        let new_window = self.new_window;
        if let Some(record) = self.workspace_mut(workspace) {
            match mode {
                ViewMode::Tiled => match new_window {
                    sweets_config::NewWindowPlacement::Master => {
                        record.tiled_order.insert(0, id);
                    }
                    sweets_config::NewWindowPlacement::Stack => record.tiled_order.push(id),
                },
                ViewMode::Floating => record.floating_stack.push(id),
            }
        }
        if focus_new
            && !minimized
            && self
                .cover_for_workspace(workspace)
                .is_none_or(|cover| cover == id)
        {
            self.remember_focus(workspace, id);
            if let Some(output) = self.output_id_for_workspace(workspace) {
                self.selected_output = Some(output);
            }
        } else {
            self.repair_workspace_focus(workspace);
        }
        self.retile_workspace(workspace);
        true
    }

    pub(crate) fn unmap_view(&mut self, id: ViewId) -> bool {
        self.clear_tiled_move_visual(id);
        self.clear_move_overlay(id);
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.lifecycle == ViewLifecycle::Unmapped {
            return false;
        }
        view.lifecycle = ViewLifecycle::Unmapped;
        view.closing = false;
        view.urgent = false;
        if view.mode == ViewMode::Floating
            && view.presentation == ViewPresentation::Normal
            && !view.minimized
        {
            view.floating_geometry = view.target;
        }
        view.presentation = ViewPresentation::Normal;
        view.minimized = false;
        view.target = None;
        let workspace = view.workspace;

        self.minimized_order.retain(|candidate| *candidate != id);
        self.remove_from_workspace(workspace, id);
        self.repair_workspace_focus(workspace);
        self.retile_workspace(workspace);
        if workspace.is_special() {
            self.hide_empty_special_workspace();
        }
        true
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
            || view.closing
            || view.minimized
            || (!normal && !covering)
        {
            return false;
        }

        view.closing = true;
        let workspace = view.workspace;
        self.retile_workspace(workspace);
        true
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
            workspace.focus_history.retain(|view| *view != id);
            if workspace.focused == Some(id) {
                workspace.focused = None;
            }
        }
    }

    pub(super) fn repair_workspace_focus(&mut self, workspace_id: WorkspaceRef) {
        if let Some(cover) = self.cover_for_workspace(workspace_id) {
            if let Some(workspace) = self.workspace_mut(workspace_id) {
                workspace.focused = Some(cover);
            }
            if let Some(view) = self.views.iter_mut().find(|view| view.id == cover) {
                view.urgent = false;
            }
            return;
        }
        let candidate = self.workspace(workspace_id).and_then(|workspace| {
            workspace
                .focused
                .filter(|id| self.is_focusable(*id))
                .or_else(|| {
                    workspace
                        .focus_history
                        .iter()
                        .rev()
                        .copied()
                        .find(|id| self.is_focusable(*id))
                })
                .or_else(|| {
                    workspace
                        .tiled_order
                        .iter()
                        .chain(workspace.floating_stack.iter())
                        .copied()
                        .find(|id| self.is_focusable(*id))
                })
        });
        if let Some(workspace) = self.workspace_mut(workspace_id) {
            workspace.focused = candidate;
        }
        if let Some(candidate) = candidate
            && let Some(view) = self.views.iter_mut().find(|view| view.id == candidate)
        {
            view.urgent = false;
        }
    }

    pub(super) fn retile_workspace(&mut self, workspace_id: WorkspaceRef) {
        let Some(workspace) = self.workspace(workspace_id) else {
            return;
        };
        let tiled = workspace
            .tiled_order
            .iter()
            .copied()
            .filter(|id| self.participates_in_tiled_layout(*id))
            .collect::<Vec<_>>();
        let floating = workspace
            .floating_stack
            .iter()
            .copied()
            .filter(|id| self.participates_in_layout(*id))
            .collect::<Vec<_>>();
        let bounds = workspace.last_bounds;
        let fullscreen_target = self.fullscreen_target(workspace_id);
        let maximized_target = self.maximized_target(workspace_id);
        let weights = tiled
            .iter()
            .filter_map(|id| self.view(*id).map(|view| view.stack_weight))
            .collect::<Vec<_>>();
        let grid_weights = tiled
            .iter()
            .filter_map(|id| self.view(*id).map(|view| view.grid_weight))
            .collect::<Vec<_>>();
        let grid_row_weights = workspace.grid_row_weights.clone();
        let dwindle_ratios = workspace.dwindle_ratios.clone();
        let gaps = self.layout_styles.gaps(workspace.layout, self.gaps);
        let targets = bounds
            .map(|bounds| {
                let stack_weights = weights.get(1..).unwrap_or_default();
                match workspace.layout {
                    sweets_config::LayoutKind::Tile => layout::master_stack_weighted(
                        bounds,
                        tiled.len(),
                        workspace.master_ratio,
                        workspace.master_position,
                        gaps,
                        stack_weights,
                    ),
                    sweets_config::LayoutKind::Monocle => layout::monocle(
                        bounds,
                        tiled.len(),
                        workspace.master_ratio,
                        workspace.master_position,
                        gaps,
                    ),
                    sweets_config::LayoutKind::Centered => layout::centered_weighted(
                        bounds,
                        tiled.len(),
                        workspace.master_ratio,
                        workspace.master_position,
                        gaps,
                        stack_weights,
                    ),
                    sweets_config::LayoutKind::Grid => layout::grid_weighted(
                        bounds,
                        tiled.len(),
                        workspace.master_ratio,
                        workspace.master_position,
                        gaps,
                        &grid_weights,
                        &grid_row_weights,
                    ),
                    sweets_config::LayoutKind::Columns => layout::columns_weighted(
                        bounds,
                        tiled.len(),
                        workspace.master_ratio,
                        workspace.master_position,
                        gaps,
                        &weights,
                    ),
                    sweets_config::LayoutKind::Deck => layout::deck(
                        bounds,
                        tiled.len(),
                        workspace.master_ratio,
                        workspace.master_position,
                        gaps,
                    ),
                    sweets_config::LayoutKind::Dwindle => layout::dwindle_weighted(
                        bounds,
                        tiled.len(),
                        workspace.master_ratio,
                        workspace.master_position,
                        gaps,
                        &dwindle_ratios,
                    ),
                }
            })
            .unwrap_or_default();
        let assignments = tiled.into_iter().zip(targets).collect::<Vec<_>>();

        for view in self
            .views
            .iter_mut()
            .filter(|view| view.workspace == workspace_id)
        {
            let previous_target = view.target;
            view.target = target_for_view(view, &assignments, &floating, bounds);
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
        let ids = self
            .workspaces
            .iter()
            .map(|workspace| workspace.id)
            .collect::<Vec<_>>();
        for id in ids {
            self.retile_workspace(id);
        }
    }
}

fn target_for_view(
    view: &ViewRecord,
    tiled: &[(ViewId, LayoutRect)],
    floating: &[ViewId],
    bounds: Option<LayoutRect>,
) -> Option<LayoutRect> {
    if view.lifecycle != ViewLifecycle::Mapped || view.minimized {
        return None;
    }
    if view.closing {
        return view.target;
    }
    if let Some(target) = tiled
        .iter()
        .find_map(|(id, target)| (*id == view.id).then_some(*target))
    {
        return Some(target);
    }
    if !floating.contains(&view.id) {
        return None;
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
