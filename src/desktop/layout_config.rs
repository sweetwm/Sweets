use super::DesktopState;
use crate::layout::{
    LayoutBorder, LayoutGaps, LayoutKind, LayoutStyleOverrides, MasterPosition, MasterRatio,
};

impl DesktopState {
    pub(crate) fn replace_center_when_single_stack(&mut self, enabled: bool) -> bool {
        if self.center_when_single_stack == enabled {
            return false;
        }
        self.center_when_single_stack = enabled;
        let affected = self
            .workspaces
            .iter()
            .filter(|workspace| workspace.layout == LayoutKind::Centered)
            .map(|workspace| workspace.id)
            .chain(
                self.specials
                    .iter()
                    .filter(|special| special.workspace.layout == LayoutKind::Centered)
                    .map(|special| special.workspace.id),
            )
            .collect::<Vec<_>>();
        for workspace in affected {
            self.retile_workspace(workspace);
        }
        true
    }

    pub(crate) fn update_layout_config(
        &mut self,
        layout: Option<LayoutKind>,
        master_ratio: Option<MasterRatio>,
        master_position: Option<MasterPosition>,
        gaps: Option<LayoutGaps>,
        border: Option<LayoutBorder>,
        layout_styles: Option<LayoutStyleOverrides>,
    ) -> bool {
        let mut changed = false;
        let mut retile = Vec::new();
        if let Some(layout) = layout {
            self.default_layout = layout;
            let configured = self
                .workspaces
                .iter()
                .map(|workspace| self.configured_layout(workspace.id))
                .collect::<Vec<_>>();
            for (workspace, layout) in self.workspaces.iter_mut().zip(configured) {
                if workspace.layout_overridden || workspace.layout == layout {
                    continue;
                }
                workspace.layout = layout;
                retile.push(workspace.id);
                changed = true;
            }
            for special in self.specials.iter_mut().filter(|special| {
                !special.workspace.layout_overridden && special.workspace.layout != layout
            }) {
                special.workspace.layout = layout;
                retile.push(special.workspace.id);
                changed = true;
            }
        }
        if let Some(master_ratio) = master_ratio {
            self.default_master_ratio = master_ratio;
            for workspace in self.workspaces.iter_mut().filter(|workspace| {
                !workspace.master_ratio_overridden && workspace.master_ratio != master_ratio
            }) {
                workspace.master_ratio = master_ratio;
                retile.push(workspace.id);
                changed = true;
            }
            for special in self.specials.iter_mut().filter(|special| {
                !special.workspace.master_ratio_overridden
                    && special.workspace.master_ratio != master_ratio
            }) {
                special.workspace.master_ratio = master_ratio;
                retile.push(special.workspace.id);
                changed = true;
            }
        }
        if let Some(master_position) = master_position {
            self.default_master_position = master_position;
            for workspace in self
                .workspaces
                .iter_mut()
                .filter(|workspace| !workspace.master_position_overridden)
            {
                if workspace.master_position == master_position {
                    continue;
                }
                workspace.master_position = master_position;
                if !matches!(workspace.layout, LayoutKind::Monocle | LayoutKind::Grid) {
                    retile.push(workspace.id);
                }
                changed = true;
            }
            for special in self.specials.iter_mut().filter(|special| {
                !special.workspace.master_position_overridden
                    && special.workspace.master_position != master_position
            }) {
                special.workspace.master_position = master_position;
                if !matches!(
                    special.workspace.layout,
                    LayoutKind::Monocle | LayoutKind::Grid
                ) {
                    retile.push(special.workspace.id);
                }
                changed = true;
            }
        }

        if let Some(gaps) = gaps
            && self.gaps != gaps
        {
            self.gaps = gaps;
            retile.extend(
                self.outputs
                    .iter()
                    .filter_map(|output| output.workspace.map(super::WorkspaceRef::from)),
            );
            retile.extend(
                self.visible_special
                    .map(|visible| super::WorkspaceRef::Special(visible.id)),
            );
            changed = true;
        }

        if let Some(border) = border
            && self.border != border
        {
            self.border = border;
            retile.extend(
                self.outputs
                    .iter()
                    .filter_map(|output| output.workspace.map(super::WorkspaceRef::from)),
            );
            retile.extend(
                self.visible_special
                    .map(|visible| super::WorkspaceRef::Special(visible.id)),
            );
            changed = true;
        }

        if let Some(styles) = layout_styles
            && self.layout_styles != styles
        {
            self.layout_styles = styles;
            retile.extend(
                self.outputs
                    .iter()
                    .filter_map(|output| output.workspace.map(super::WorkspaceRef::from)),
            );
            retile.extend(
                self.visible_special
                    .map(|visible| super::WorkspaceRef::Special(visible.id)),
            );
            changed = true;
        }

        retile.sort_by_key(|workspace| {
            (
                workspace.numbered().map_or(0, |id| id.number()),
                workspace.special().map_or(0, super::SpecialId::number),
            )
        });
        retile.dedup();
        for workspace in retile {
            self.retile_workspace(workspace);
        }
        changed
    }

    #[cfg(test)]
    pub(crate) fn update_default_master_ratio(&mut self, master_ratio: MasterRatio) -> bool {
        self.update_layout_config(None, Some(master_ratio), None, None, None, None)
    }

    pub(crate) fn replace_layout_styles(&mut self, styles: LayoutStyleOverrides) {
        self.layout_styles = styles;
    }

    pub(super) fn gaps_for_workspace(&self, workspace: super::WorkspaceRef) -> LayoutGaps {
        self.workspace(workspace)
            .map(|workspace| self.gaps_for(workspace))
            .unwrap_or(self.gaps)
    }
}

#[cfg(test)]
mod tests {
    use super::DesktopState;
    use crate::{
        desktop::{StackingClass, ViewId},
        layout::{
            LayoutBorder, LayoutEdges, LayoutGaps, LayoutKind, LayoutRect, LayoutStyleOverrides,
            MasterPosition,
        },
    };

    #[test]
    fn smart_gaps_ignore_floating_views_and_a_sole_tile_can_enter_a_move() {
        let mut desktop = DesktopState::default();
        let bounds = LayoutRect::new((0, 0), (1000, 800));
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test("test", bounds)]);
        assert!(desktop.update_layout_config(
            None,
            None,
            None,
            Some(LayoutGaps::uniform(8, 8, true)),
            None,
            None,
        ));

        let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(tiled));
        assert!(desktop.map_view(floating));
        assert_eq!(desktop.target(tiled), Some(bounds));
        assert!(desktop.smart_gaps_suppress_corner_radius(tiled, bounds));
        assert!(!desktop.smart_gaps_suppress_corner_radius(floating, bounds));

        assert!(desktop.begin_floating_grab(tiled).is_some());
        assert!(desktop.is_floating(tiled));
        assert_eq!(desktop.target(tiled), Some(bounds));
        assert!(!desktop.smart_gaps_suppress_corner_radius(tiled, bounds));

        assert!(desktop.toggle_focused_floating((1, 1)));
        assert!(!desktop.is_floating(tiled));
        assert_eq!(desktop.target(tiled), Some(bounds));
        assert!(desktop.smart_gaps_suppress_corner_radius(tiled, bounds));

        let second = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(second));
        assert_eq!(
            desktop.target(second),
            Some(LayoutRect::new((8, 8), (488, 784)))
        );
        assert_eq!(
            desktop.target(tiled),
            Some(LayoutRect::new((504, 8), (488, 784)))
        );
        assert!(
            !desktop
                .smart_gaps_suppress_corner_radius(tiled, LayoutRect::new((504, 8), (488, 784)))
        );
        assert!(
            !desktop.smart_gaps_suppress_corner_radius(second, LayoutRect::new((8, 8), (488, 784)))
        );
        // a held outgoing sole-window presentation remains square until its
        // full-work-area geometry is replaced by the committed split.
        assert!(desktop.smart_gaps_suppress_corner_radius(tiled, bounds));

        let work_area = LayoutRect::new((0, 32), (1000, 768));
        assert!(desktop.set_output_work_areas(&[("test".to_owned(), work_area)]));
        assert_eq!(
            desktop.target(second),
            Some(LayoutRect::new((8, 40), (488, 752)))
        );
        assert_eq!(
            desktop.target(tiled),
            Some(LayoutRect::new((504, 40), (488, 752)))
        );

        assert!(desktop.set_fullscreen(second, None, true));
        assert_eq!(desktop.target(second), Some(bounds));
        assert!(desktop.set_fullscreen(second, None, false));
        assert_eq!(
            desktop.target(second),
            Some(LayoutRect::new((8, 40), (488, 752)))
        );
    }

    #[test]
    fn smart_gap_radius_follows_monocles_single_visible_slot() {
        let mut desktop = DesktopState::default();
        let bounds = LayoutRect::new((0, 0), (1000, 800));
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test("test", bounds)]);
        assert!(desktop.update_layout_config(
            Some(LayoutKind::Monocle),
            None,
            None,
            Some(LayoutGaps::uniform(8, 8, true)),
            None,
            None,
        ));

        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        let second = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(first));
        assert!(desktop.map_view(second));

        assert_eq!(desktop.target(first), Some(bounds));
        assert_eq!(desktop.target(second), Some(bounds));
        assert!(desktop.smart_gaps_suppress_corner_radius(first, bounds));
        assert!(desktop.smart_gaps_suppress_corner_radius(second, bounds));
    }

    #[test]
    fn workspace_urgency_folds_mapped_members_including_minimized_views() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let first = desktop.create_view(false).expect("first");
        let second = desktop.create_view(false).expect("second");
        let focused = desktop.create_view(false).expect("focused");
        assert!(desktop.map_view(first));
        assert!(desktop.map_view(second));
        assert!(desktop.map_view(focused));
        assert!(desktop.set_urgent(first));
        assert!(desktop.set_urgent(second));
        assert!(desktop.set_minimized(first, true));
        let current = |desktop: &DesktopState| {
            desktop
                .workspace_snapshots()
                .into_iter()
                .find(|workspace| workspace.id.number() == 1)
                .expect("workspace one")
        };
        assert!(current(&desktop).urgent);
        assert!(current(&desktop).windows.contains(&first));
        assert!(desktop.set_urgent_state(first, false));
        assert!(current(&desktop).urgent, "another urgent window remains");
        assert!(desktop.set_urgent_state(second, false));
        assert!(!current(&desktop).urgent);
        assert!(desktop.set_urgent(second));
        assert!(desktop.focus(second));
        assert!(
            !current(&desktop).urgent,
            "focus clears the last urgent mark"
        );
    }

    #[test]
    fn smart_borders_ignore_floats_and_urgency_clears_on_focus_and_unmap() {
        let mut desktop = DesktopState::default();
        let bounds = LayoutRect::new((0, 0), (1000, 800));
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test("test", bounds)]);
        assert!(desktop.update_layout_config(
            None,
            None,
            None,
            None,
            Some(LayoutBorder {
                width: 4,
                smart: true,
            }),
            None,
        ));

        let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(tiled));
        assert_eq!(desktop.content_target(tiled), desktop.target(tiled));

        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(floating));
        let floating_outer = desktop.target(floating).unwrap_or(bounds);
        assert_eq!(
            desktop.content_target(floating),
            Some(floating_outer.inset(4))
        );
        assert!(desktop.set_borderless(floating, true));
        assert_eq!(desktop.content_target(floating), Some(floating_outer));
        assert!(desktop.set_borderless(floating, false));
        assert!(desktop.set_stacking_class(tiled, StackingClass::Above));
        assert!(desktop.set_stacking_class(floating, StackingClass::Below));
        assert_eq!(
            desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
            vec![tiled, floating]
        );
        assert!(!desktop.set_urgent(floating));

        assert!(desktop.focus(tiled));
        assert!(desktop.set_urgent(floating));
        assert!(desktop.is_urgent(floating));
        assert!(desktop.focus(floating));
        assert!(!desktop.is_urgent(floating));

        assert!(desktop.focus(tiled));
        assert!(desktop.set_urgent(floating));
        assert!(desktop.unmap_view(floating));
        assert!(!desktop.is_urgent(floating));

        let second = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(second));
        assert_eq!(
            desktop.content_target(tiled),
            desktop.target(tiled).map(|target| target.inset(4))
        );
        assert!(desktop.set_fullscreen(second, None, true));
        assert_eq!(desktop.content_target(second), desktop.target(second));
    }

    #[test]
    fn stacking_override_toggles_against_normal_and_reload_restores_the_baseline() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let view = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));
        assert!(desktop.set_stacking_class(view, StackingClass::Below));

        assert!(desktop.toggle_stacking_override(view, StackingClass::Above));
        assert_eq!(desktop.stacking_class(view), StackingClass::Above);
        assert!(desktop.toggle_stacking_override(view, StackingClass::Above));
        assert_eq!(desktop.stacking_class(view), StackingClass::Normal);
        assert!(desktop.has_stacking_overrides());

        assert!(desktop.clear_stacking_overrides());
        assert_eq!(desktop.stacking_class(view), StackingClass::Below);
        assert!(!desktop.has_stacking_overrides());
    }

    #[test]
    fn layout_border_width_overrides_only_tiled_windows_and_falls_back_globally() {
        let mut desktop = DesktopState::default();
        let bounds = LayoutRect::new((0, 0), (1000, 800));
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test("test", bounds)]);
        assert!(desktop.update_layout_config(
            None,
            None,
            None,
            None,
            Some(LayoutBorder {
                width: 4,
                smart: false,
            }),
            Some(LayoutStyleOverrides::with_border_widths(&[
                (LayoutKind::Tile, 0),
                (LayoutKind::Monocle, 6),
            ])),
        ));

        let pending = desktop.create_view(false).unwrap_or(ViewId(0));
        assert_eq!(desktop.initial_content_target(pending), Some(bounds));
        assert!(desktop.map_view(pending));
        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(floating));

        assert_eq!(desktop.content_target(pending), desktop.target(pending));
        assert_eq!(
            desktop.content_target(floating),
            desktop.target(floating).map(|target| target.inset(4))
        );

        assert!(desktop.set_layout(LayoutKind::Monocle));
        assert_eq!(
            desktop.content_target(pending),
            desktop.target(pending).map(|target| target.inset(6))
        );
        assert_eq!(
            desktop.content_target(floating),
            desktop.target(floating).map(|target| target.inset(4))
        );

        assert!(desktop.set_layout(LayoutKind::Grid));
        assert_eq!(
            desktop.content_target(pending),
            desktop.target(pending).map(|target| target.inset(4))
        );
    }

    #[test]
    fn a_rule_border_width_wins_over_the_layout_style_and_the_global_width() {
        let mut desktop = DesktopState::default();
        let bounds = LayoutRect::new((0, 0), (1000, 800));
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test("test", bounds)]);
        assert!(desktop.update_layout_config(
            None,
            None,
            None,
            None,
            Some(LayoutBorder {
                width: 4,
                smart: false,
            }),
            Some(LayoutStyleOverrides::with_border_widths(&[(
                LayoutKind::Tile,
                10,
            )])),
        ));

        let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(tiled));
        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(floating));
        assert_eq!(desktop.border_width(tiled), 10);
        assert_eq!(desktop.border_width(floating), 4);

        assert!(desktop.set_rule_border_width(tiled, Some(6)));
        assert!(desktop.set_rule_border_width(floating, Some(6)));
        assert_eq!(desktop.border_width(tiled), 6);
        assert_eq!(desktop.border_width(floating), 6);
        assert_eq!(
            desktop.content_target(tiled),
            desktop.target(tiled).map(|target| target.inset(6))
        );

        // `border = false` removes the ring, so the content fills the slot
        assert!(desktop.set_rule_border_width(tiled, Some(0)));
        assert_eq!(desktop.content_target(tiled), desktop.target(tiled));

        // `border = true` gives the inherited width back
        assert!(desktop.set_rule_border_width(tiled, None));
        assert_eq!(desktop.border_width(tiled), 10);
        assert!(!desktop.set_rule_border_width(tiled, None));

        // a client that draws its own X11 decoration still wins
        assert_eq!(desktop.border_width(floating), 6);
        assert!(desktop.set_borderless(floating, true));
        assert_eq!(desktop.border_width(floating), 0);
    }

    #[test]
    fn layout_gap_overrides_merge_fields_and_follow_layout_switches() {
        let mut desktop = DesktopState::default();
        let bounds = LayoutRect::new((0, 0), (1000, 800));
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test("test", bounds)]);
        let styles = LayoutStyleOverrides::default()
            .with_gaps(
                LayoutKind::Tile,
                Some(0),
                Some(LayoutEdges::uniform(4)),
                Some(true),
            )
            .with_gaps(
                LayoutKind::Monocle,
                None,
                Some(LayoutEdges::uniform(16)),
                Some(false),
            );
        assert!(desktop.update_layout_config(
            None,
            None,
            None,
            Some(LayoutGaps::uniform(8, 8, false)),
            None,
            Some(styles),
        ));

        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        assert_eq!(desktop.initial_target(first), Some(bounds));
        assert!(desktop.map_view(first));
        assert_eq!(desktop.target(first), Some(bounds));
        assert!(desktop.smart_gaps_suppress_corner_radius(first, bounds));

        let second = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(second));
        assert_eq!(
            desktop.target(second),
            Some(LayoutRect::new((4, 4), (496, 792)))
        );
        assert_eq!(
            desktop.target(first),
            Some(LayoutRect::new((500, 4), (496, 792)))
        );
        assert!(
            !desktop
                .smart_gaps_suppress_corner_radius(first, desktop.target(first).unwrap_or(bounds))
        );
        assert!(desktop.set_maximized(first, true));
        assert_eq!(
            desktop.target(first),
            Some(LayoutRect::new((4, 4), (992, 792)))
        );
        assert!(desktop.set_maximized(first, false));

        assert!(desktop.set_layout(LayoutKind::Monocle));
        let monocle = LayoutRect::new((16, 16), (968, 768));
        assert_eq!(desktop.target(first), Some(monocle));
        assert_eq!(desktop.target(second), Some(monocle));
        assert!(!desktop.smart_gaps_suppress_corner_radius(first, monocle));

        assert!(desktop.set_layout(LayoutKind::Grid));
        assert_eq!(
            desktop.target(first),
            Some(LayoutRect::new((504, 8), (488, 784)))
        );
        assert_eq!(
            desktop.target(second),
            Some(LayoutRect::new((8, 8), (488, 784)))
        );
    }

    #[test]
    fn layout_corner_radius_applies_only_to_tiled_views_and_follows_layout_switches() {
        let mut desktop = DesktopState::default();
        let bounds = LayoutRect::new((0, 0), (1000, 800));
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test("test", bounds)]);
        let tile_radius = sweets_config::CornerRadius::uniform(6);
        let monocle_radius = sweets_config::CornerRadius::from_corners([1, 2, 3, 4]);
        let styles = LayoutStyleOverrides::default()
            .with_corner_radius(LayoutKind::Tile, tile_radius)
            .with_corner_radius(LayoutKind::Monocle, monocle_radius);
        assert!(desktop.update_layout_config(None, None, None, None, None, Some(styles)));

        let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(tiled));
        assert!(desktop.map_view(floating));
        assert_eq!(desktop.style_corner_radius(tiled), Some(tile_radius));
        assert_eq!(desktop.style_corner_radius(floating), None);

        assert!(desktop.set_layout(LayoutKind::Monocle));
        assert_eq!(desktop.style_corner_radius(tiled), Some(monocle_radius));
        assert_eq!(desktop.style_corner_radius(floating), None);

        assert!(desktop.set_layout(LayoutKind::Grid));
        assert_eq!(desktop.style_corner_radius(tiled), None);
    }

    #[test]
    fn layout_reload_preserves_a_workspace_runtime_override() {
        let mut desktop = DesktopState::default();
        let bounds = LayoutRect::new((0, 0), (1000, 600));
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test("test", bounds)]);
        let views: [ViewId; 4] =
            std::array::from_fn(|_| desktop.create_view(false).unwrap_or(ViewId(0)));
        for view in views {
            assert!(desktop.map_view(view));
        }
        let master = views[3];

        assert!(desktop.update_layout_config(
            Some(crate::layout::LayoutKind::Centered),
            None,
            None,
            None,
            None,
            None,
        ));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((250, 0), (500, 600)))
        );
        assert!(desktop.set_layout(crate::layout::LayoutKind::Tile));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (500, 600)))
        );

        assert!(desktop.update_layout_config(
            Some(crate::layout::LayoutKind::Tile),
            None,
            None,
            None,
            None,
            None,
        ));
        assert!(desktop.update_layout_config(
            Some(crate::layout::LayoutKind::Centered),
            None,
            None,
            None,
            None,
            None,
        ));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (500, 600)))
        );
    }

    #[test]
    fn master_position_reload_updates_defaults_but_preserves_runtime_overrides() {
        let mut desktop = DesktopState::default();
        let bounds = LayoutRect::new((0, 0), (1000, 600));
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test("test", bounds)]);
        let views: [ViewId; 2] =
            std::array::from_fn(|_| desktop.create_view(false).unwrap_or(ViewId(0)));
        for view in views {
            assert!(desktop.map_view(view));
        }
        let master = views[1];

        assert!(desktop.update_layout_config(
            None,
            None,
            Some(MasterPosition::Right),
            None,
            None,
            None,
        ));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((500, 0), (500, 600)))
        );
        assert!(desktop.update_layout_config(
            Some(LayoutKind::Centered),
            None,
            None,
            None,
            None,
            None,
        ));
        assert!(desktop.update_layout_config(
            Some(LayoutKind::Dwindle),
            None,
            None,
            None,
            None,
            None,
        ));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((500, 0), (500, 600)))
        );

        assert!(desktop.cycle_master_position(super::super::CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 300), (1000, 300)))
        );
        assert!(desktop.update_layout_config(
            None,
            None,
            Some(MasterPosition::Top),
            None,
            None,
            None,
        ));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 300), (1000, 300)))
        );

        assert!(desktop.switch_workspace(super::super::WorkspaceId::shared(2)));
        let other: [ViewId; 2] =
            std::array::from_fn(|_| desktop.create_view(false).unwrap_or(ViewId(0)));
        for view in other {
            assert!(desktop.map_view(view));
        }
        assert_eq!(
            desktop.target(other[1]),
            Some(LayoutRect::new((0, 0), (1000, 300)))
        );
    }
}
