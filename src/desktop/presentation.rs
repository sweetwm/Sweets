use super::{DesktopState, ViewId, ViewLifecycle, ViewPresentation, WorkspaceRef};
use crate::layout::LayoutRect;
use sweets_config::MaximizeMode;

impl DesktopState {
    pub(crate) fn is_maximized(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| view.presentation == ViewPresentation::Maximized)
    }

    pub(crate) fn is_maximized_to_edges(&self, id: ViewId) -> bool {
        self.maximize_mode == MaximizeMode::Edges && self.is_maximized(id)
    }

    pub(crate) fn replace_maximize_mode(&mut self, mode: MaximizeMode) -> bool {
        if self.maximize_mode == mode {
            return false;
        }
        self.maximize_mode = mode;
        let workspaces = self
            .views
            .iter()
            .filter(|view| view.presentation == ViewPresentation::Maximized)
            .map(|view| view.workspace)
            .collect::<std::collections::HashSet<_>>();
        for workspace in workspaces {
            self.retile_workspace(workspace);
        }
        true
    }

    pub(crate) fn is_minimized(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| view.minimized)
    }

    pub(crate) fn is_covering(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| {
            matches!(
                view.presentation,
                ViewPresentation::Maximized | ViewPresentation::Fullscreen
            )
        })
    }

    pub(crate) fn set_maximized(&mut self, id: ViewId, maximized: bool) -> bool {
        let Some(view) = self.view(id) else {
            return false;
        };
        if maximized
            && view.mode == super::ViewMode::Tiled
            && self.layout_for_view(id) == Some(crate::layout::LayoutKind::Monocle)
        {
            return false;
        }
        if !maximized && view.presentation != ViewPresentation::Maximized {
            return false;
        }
        self.set_presentation(
            id,
            if maximized {
                ViewPresentation::Maximized
            } else {
                ViewPresentation::Normal
            },
        )
    }

    pub(crate) fn set_minimized(&mut self, id: ViewId, minimized: bool) -> bool {
        if let Some(name) = self.scratchpad_name_for_view(id) {
            return minimized
                && self
                    .request_scratchpad(
                        &name,
                        sweets_config::ScratchpadAction::Hide,
                        std::time::Instant::now(),
                        std::time::Duration::ZERO,
                    )
                    .changed;
        }
        let Some(index) = self.views.iter().position(|view| view.id == id) else {
            return false;
        };
        if self.views[index].minimized == minimized {
            return false;
        }

        let workspace = self.views[index].workspace;
        self.views[index].minimized = minimized;
        self.minimized_order.retain(|candidate| *candidate != id);
        if minimized {
            self.minimized_order.push(id);
        } else if self.views[index].lifecycle == ViewLifecycle::Mapped
            && matches!(
                self.views[index].presentation,
                ViewPresentation::Maximized | ViewPresentation::Fullscreen
            )
        {
            self.normalize_other_covers(workspace, id);
        }

        self.retile_workspace(workspace);
        self.repair_workspace_focus(workspace);
        true
    }

    #[cfg(test)]
    pub(crate) fn restore_last_minimized(&mut self) -> Option<ViewId> {
        let id = self.last_minimized()?;
        self.set_minimized(id, false).then_some(id)
    }

    pub(crate) fn last_minimized(&self) -> Option<ViewId> {
        self.minimized_order
            .iter()
            .rev()
            .copied()
            .find(|id| self.is_mapped(*id) && self.is_minimized(*id))
    }

    pub(super) fn set_presentation(&mut self, id: ViewId, presentation: ViewPresentation) -> bool {
        let Some(index) = self.views.iter().position(|view| view.id == id) else {
            return false;
        };
        if self.views[index].presentation == presentation {
            return false;
        }

        let workspace = self.views[index].workspace;
        if presentation != ViewPresentation::Normal {
            if self.views[index].active_pin().is_some() {
                tracing::debug!(?id, "pin suspended: the view now covers its workspace");
            }
            if self.views[index].lifecycle == ViewLifecycle::Mapped && !self.views[index].minimized
            {
                self.normalize_other_covers(workspace, id);
                self.remember_focus(workspace, id);
                self.raise_floating(workspace, id);
            }
        }
        self.views[index].presentation = presentation;
        if presentation == ViewPresentation::Normal {
            self.restore_pin(id);
        }
        self.retile_workspace(workspace);
        self.repair_workspace_focus(workspace);
        true
    }

    pub(super) fn cover_for_workspace(&self, workspace: WorkspaceRef) -> Option<ViewId> {
        self.views
            .iter()
            .filter(|view| {
                view.workspace == workspace
                    && view.lifecycle == ViewLifecycle::Mapped
                    && view.closing.is_none()
                    && !view.minimized
                    && self.special_allows_view(view.id)
                    && self.special_parent_is_shown(view.id)
            })
            .find(|view| view.presentation == ViewPresentation::Fullscreen)
            .or_else(|| {
                self.views.iter().find(|view| {
                    view.workspace == workspace
                        && view.lifecycle == ViewLifecycle::Mapped
                        && view.closing.is_none()
                        && !view.minimized
                        && self.special_allows_view(view.id)
                        && self.special_parent_is_shown(view.id)
                        && view.presentation == ViewPresentation::Maximized
                })
            })
            .map(|view| view.id)
    }

    pub(super) fn maximized_target(&self, workspace: WorkspaceRef) -> Option<LayoutRect> {
        match self.maximize_mode {
            MaximizeMode::Gaps => self
                .bounds_for_workspace(workspace)
                .map(|bounds| self.gaps_for_workspace(workspace).maximize_bounds(bounds)),
            MaximizeMode::Edges if workspace.is_special() => self
                .output_id_for_workspace(workspace)
                .and_then(|id| self.outputs.iter().find(|output| output.id == id))
                .map(|output| output.work_area),
            MaximizeMode::Edges => self.bounds_for_workspace(workspace),
        }
    }

    /// returns another window covering `id`'s workspace to normal
    pub(crate) fn exit_cover_over(&mut self, id: ViewId) -> bool {
        let Some(workspace) = self.view(id).map(|view| view.workspace) else {
            return false;
        };
        let mut changed = false;
        // Each iteration removes one shown tool cover from this output.
        while let Some(cover) = self.scratchpad_cover_obscuring(id) {
            if !self.set_presentation(cover, ViewPresentation::Normal) {
                break;
            }
            changed = true;
        }
        let Some(cover) = self
            .cover_for_workspace(workspace)
            .filter(|cover| *cover != id && !self.scratchpad_descendant_of(id, *cover))
        else {
            return changed;
        };
        tracing::debug!(?id, ?cover, "explicit focus exits the workspace cover");
        changed | self.set_presentation(cover, ViewPresentation::Normal)
    }

    pub(super) fn exit_cover(&mut self, workspace: WorkspaceRef) -> bool {
        let Some(id) = self.cover_for_workspace(workspace) else {
            return false;
        };
        self.set_presentation(id, ViewPresentation::Normal)
    }

    pub(super) fn exit_cover_for_opening(
        &mut self,
        opening: ViewId,
        cover: ViewId,
        policy: sweets_config::ExitCoverOnOpen,
    ) -> bool {
        let enabled = match self.view(cover).map(|view| view.presentation) {
            Some(ViewPresentation::Maximized) => policy.maximized,
            Some(ViewPresentation::Fullscreen) => policy.fullscreen,
            _ => false,
        };
        if !enabled {
            tracing::debug!(
                ?opening,
                ?cover,
                "opening kept the workspace cover: cover kind disabled"
            );
            return false;
        }
        if !self.is_on_shown_workspace(opening)
            || self.special_obscures_view(opening)
            || self.is_scratchpad(opening)
            || self.is_pinned(opening)
            || self.view(opening).is_some_and(|view| view.parent.is_some())
        {
            tracing::debug!(
                ?opening,
                ?cover,
                "opening kept the workspace cover: window cannot take foreground focus"
            );
            return false;
        }
        tracing::debug!(?opening, ?cover, "new window exits the workspace cover");
        self.set_presentation(cover, ViewPresentation::Normal)
    }

    pub(super) fn normalize_other_covers(&mut self, workspace: WorkspaceRef, id: ViewId) {
        if !self.special_allows_view(id) || !self.special_parent_is_shown(id) {
            return;
        }
        let mut restored_pins = Vec::new();
        for view in self.views.iter_mut().filter(|view| {
            view.workspace == workspace
                && view.id != id
                && !view.minimized
                && matches!(
                    view.presentation,
                    ViewPresentation::Maximized | ViewPresentation::Fullscreen
                )
        }) {
            view.presentation = ViewPresentation::Normal;
            if view.active_pin().is_some() {
                restored_pins.push(view.id);
            }
        }
        for view in restored_pins {
            self.restore_pin(view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desktop::OutputDescriptor,
        layout::{LayoutBorder, LayoutGaps, LayoutKind, MasterRatio},
    };

    fn desktop_with_work_area() -> DesktopState {
        let mut desktop = DesktopState::new(
            LayoutKind::default(),
            MasterRatio::default(),
            sweets_config::MasterPosition::default(),
            LayoutGaps::uniform(8, 8, false),
            LayoutBorder::default(),
            sweets_config::WorkspaceMode::default(),
        );
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "main",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        assert!(
            desktop.set_output_work_areas(&[(
                "main".to_owned(),
                LayoutRect::new((0, 40), (1000, 760)),
            )])
        );
        desktop
    }

    #[test]
    fn maximize_and_fullscreen_share_one_cover_and_restore_normal_geometry() {
        let mut desktop = desktop_with_work_area();
        let sibling = desktop.create_view(false).unwrap_or(ViewId(0));
        let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(sibling));
        assert!(desktop.map_view(tiled));
        assert!(desktop.map_view(floating));
        assert!(desktop.focus(tiled));
        let tiled_target = desktop.target(tiled);

        assert!(desktop.set_maximized(tiled, true));
        assert_eq!(
            desktop.target(tiled),
            Some(LayoutRect::new((8, 48), (984, 744)))
        );
        assert!(desktop.is_maximized(tiled));
        assert!(!desktop.is_fullscreen(tiled));
        assert!(!desktop.is_visible(sibling));
        assert!(!desktop.is_visible(floating));

        assert!(desktop.set_fullscreen(tiled, None, true));
        assert!(!desktop.is_maximized(tiled));
        assert!(desktop.is_fullscreen(tiled));
        assert_eq!(
            desktop.target(tiled),
            Some(LayoutRect::new((0, 0), (1000, 800)))
        );
        assert!(desktop.set_fullscreen(tiled, None, false));
        assert_eq!(desktop.target(tiled), tiled_target);
        assert!(desktop.is_visible(sibling));

        assert!(desktop.focus(floating));
        let floating_target = desktop.target(floating);
        assert!(desktop.set_maximized(floating, true));
        assert!(desktop.set_maximized(floating, false));
        assert_eq!(desktop.target(floating), floating_target);
        assert!(desktop.is_floating(floating));
    }

    #[test]
    fn edge_maximize_uses_the_same_work_area_for_initial_and_live_content() {
        let mut desktop = desktop_with_work_area();
        let view = desktop.create_view(true).expect("floating view");
        assert!(desktop.set_rule_border_width(view, Some(12)));
        assert!(desktop.set_maximized(view, true));
        let gapped = LayoutRect::new((20, 60), (960, 720));
        assert_eq!(desktop.initial_content_target(view), Some(gapped));

        let work_area = LayoutRect::new((0, 40), (1000, 760));
        assert!(desktop.replace_maximize_mode(MaximizeMode::Edges));
        assert_eq!(desktop.initial_content_target(view), Some(work_area));
        assert!(desktop.map_view(view));
        assert_eq!(desktop.content_target(view), Some(work_area));

        assert!(desktop.replace_maximize_mode(MaximizeMode::Gaps));
        assert_eq!(desktop.content_target(view), Some(gapped));
        assert!(desktop.is_maximized(view));
    }

    #[test]
    fn monocle_reveals_the_recent_tiled_view_keeps_floats_and_rejects_tiled_maximize() {
        let mut desktop = desktop_with_work_area();
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        let second = desktop.create_view(false).unwrap_or(ViewId(0));
        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(first));
        assert!(desktop.map_view(second));
        assert!(desktop.map_view(floating));
        assert!(desktop.set_layout(LayoutKind::Monocle));

        let monocle_target = LayoutRect::new((8, 48), (984, 744));
        assert_eq!(desktop.target(first), Some(monocle_target));
        assert_eq!(desktop.target(second), Some(monocle_target));
        assert!(!desktop.is_visible(first));
        assert!(desktop.is_visible(second));
        assert!(desktop.is_visible(floating));
        assert_eq!(
            desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
            vec![floating, second]
        );

        assert!(desktop.focus(first));
        assert!(desktop.is_visible(first));
        assert!(!desktop.is_visible(second));
        assert!(desktop.is_visible(floating));
        assert_eq!(
            desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
            vec![floating, first]
        );
        assert!(!desktop.set_maximized(first, true));
        assert!(!desktop.resize_focused(
            super::super::ResizeAxis::Horizontal,
            super::super::ResizeDirection::Grow,
        ));
        assert!(!desktop.cycle_master_position(super::super::CycleDirection::Next));

        assert!(desktop.focus(floating));
        assert!(desktop.is_visible(first));
        assert!(desktop.is_visible(floating));
        assert!(desktop.set_maximized(floating, true));
    }

    #[test]
    fn deck_keeps_the_master_and_recent_stack_view_visible_below_floats() {
        let mut desktop = desktop_with_work_area();
        let oldest = desktop.create_view(false).unwrap_or(ViewId(0));
        let recent_stack = desktop.create_view(false).unwrap_or(ViewId(0));
        let master = desktop.create_view(false).unwrap_or(ViewId(0));
        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(oldest));
        assert!(desktop.map_view(recent_stack));
        assert!(desktop.map_view(master));
        assert!(desktop.map_view(floating));
        assert!(desktop.set_layout(LayoutKind::Deck));

        assert_ne!(desktop.target(master), desktop.target(recent_stack));
        assert_eq!(desktop.target(oldest), desktop.target(recent_stack));
        assert!(desktop.is_visible(master));
        assert!(desktop.is_visible(recent_stack));
        assert!(!desktop.is_visible(oldest));
        assert!(desktop.is_visible(floating));
        assert_eq!(
            desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
            vec![floating, master, recent_stack]
        );

        assert!(desktop.focus(oldest));
        assert!(desktop.is_visible(master));
        assert!(desktop.is_visible(oldest));
        assert!(!desktop.is_visible(recent_stack));
        assert_eq!(
            desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
            vec![floating, oldest, master]
        );

        assert!(desktop.focus(master));
        assert!(desktop.is_visible(oldest));
        let geometry = [master, oldest, recent_stack]
            .into_iter()
            .filter_map(|view| desktop.target(view).map(|target| (view, target)))
            .collect::<Vec<_>>();
        assert!(desktop.focus_direction(super::super::Direction::Right, &geometry, true));
        assert_eq!(desktop.focused(), Some(oldest));
        assert!(desktop.set_maximized(master, true));
        assert!(desktop.is_visible(master));
        assert_eq!(
            desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
            vec![master]
        );
    }

    #[test]
    fn layout_occlusion_is_distinguished_from_a_cover_and_from_leaving() {
        let mut desktop = desktop_with_work_area();
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        let second = desktop.create_view(false).unwrap_or(ViewId(0));
        for id in [first, second] {
            assert!(desktop.map_view(id));
        }
        assert!(desktop.focus(first));

        assert!(!desktop.is_occluded_by_layout(second));

        assert!(desktop.set_layout(LayoutKind::Monocle));
        assert!(desktop.is_visible(first));
        assert!(desktop.is_occluded_by_layout(second));

        assert!(desktop.set_layout(LayoutKind::Tile));
        assert!(desktop.set_maximized(first, true));
        assert!(!desktop.is_visible(second));
        assert!(!desktop.is_occluded_by_layout(second));
        assert!(desktop.set_maximized(first, false));

        // leaving the desktop is not occlusion either
        assert!(desktop.set_layout(LayoutKind::Monocle));
        assert!(desktop.is_occluded_by_layout(second));
        assert!(desktop.set_minimized(second, true));
        assert!(!desktop.is_occluded_by_layout(second));
    }

    #[test]
    fn minimized_views_leave_live_policy_but_keep_order_and_presentation() {
        let mut desktop = desktop_with_work_area();
        let oldest = desktop.create_view(false).unwrap_or(ViewId(0));
        let survivor = desktop.create_view(false).unwrap_or(ViewId(0));
        let minimized = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(oldest));
        assert!(desktop.map_view(survivor));
        assert!(desktop.map_view(minimized));
        let original_target = desktop.target(minimized);

        assert!(desktop.set_maximized(minimized, true));
        assert!(desktop.set_minimized(minimized, true));
        assert!(desktop.is_mapped(minimized));
        assert!(desktop.is_minimized(minimized));
        assert!(desktop.is_maximized(minimized));
        assert_eq!(desktop.target(minimized), None);
        assert!(!desktop.is_visible(minimized));
        assert_eq!(desktop.focused(), Some(survivor));
        assert!(
            desktop
                .stacking_top_to_bottom()
                .all(|candidate| candidate != minimized)
        );

        assert!(desktop.set_minimized(minimized, false));
        assert!(desktop.is_maximized(minimized));
        assert!(desktop.is_visible(minimized));
        assert_eq!(desktop.focused(), Some(minimized));
        assert!(desktop.set_maximized(minimized, false));
        assert_eq!(desktop.target(minimized), original_target);
    }

    #[test]
    fn restore_last_minimized_uses_minimize_recency() {
        let mut desktop = desktop_with_work_area();
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        let second = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(first));
        assert!(desktop.map_view(second));
        assert!(desktop.set_minimized(second, true));
        assert!(desktop.set_minimized(first, true));

        assert_eq!(desktop.restore_last_minimized(), Some(first));
        assert!(!desktop.is_minimized(first));
        assert!(desktop.is_minimized(second));
        assert_eq!(desktop.restore_last_minimized(), Some(second));
        assert_eq!(desktop.restore_last_minimized(), None);
    }
}
