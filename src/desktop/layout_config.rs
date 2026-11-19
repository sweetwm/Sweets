use sweets_config::{
    ScrollingConfig, StripDirection, StripDirectionPreference, WorkspaceLayoutOverride,
};

use super::{DesktopState, OutputOverrides, WorkspaceOverrides, WorkspaceRecord, WorkspaceRef};
use crate::layout::{
    LayoutBorder, LayoutEdges, LayoutGaps, LayoutKind, LayoutRect, LayoutStyleOverrides,
    MasterCount, MasterPosition, MasterRatio,
};

#[derive(Clone, Debug, Default)]
pub(crate) struct WorkspaceLayoutUpdate {
    pub(crate) layout: Option<LayoutKind>,
    pub(crate) master_ratio: Option<MasterRatio>,
    pub(crate) master_count: Option<MasterCount>,
    pub(crate) master_position: Option<sweets_config::MasterPosition>,
    pub(crate) scrolling: Option<ScrollingConfig>,
    pub(crate) overrides: Option<WorkspaceOverrides>,
    pub(crate) struts: Option<LayoutEdges>,
    pub(crate) output_overrides: Option<OutputOverrides>,
}

#[derive(Clone, Copy)]
struct ConfiguredWorkspaceLayout {
    layout: LayoutKind,
    master_ratio: MasterRatio,
    master_count: MasterCount,
    master_position: sweets_config::MasterPosition,
    strip_direction: StripDirectionPreference,
}

#[derive(Clone, Copy)]
pub(super) struct WorkspaceLayoutDefaults {
    layout: LayoutKind,
    pub(super) master_ratio: MasterRatio,
    pub(super) master_count: MasterCount,
    pub(super) master_position: MasterPosition,
    pub(super) strip_direction: StripDirection,
}

impl ConfiguredWorkspaceLayout {
    fn resolve(
        self,
        rule: WorkspaceLayoutOverride,
        bounds: Option<LayoutRect>,
    ) -> WorkspaceLayoutDefaults {
        let portrait = bounds.is_some_and(|area| area.size.0 < area.size.1);
        WorkspaceLayoutDefaults {
            layout: rule.layout.unwrap_or(self.layout),
            master_ratio: rule
                .master_percent
                .map_or(self.master_ratio, MasterRatio::new),
            master_count: rule
                .master_count
                .map_or(self.master_count, MasterCount::from),
            master_position: MasterPosition::resolve(
                rule.master_position.unwrap_or(self.master_position),
                portrait,
            ),
            strip_direction: rule
                .direction
                .unwrap_or(self.strip_direction)
                .resolve(portrait),
        }
    }
}

impl WorkspaceLayoutDefaults {
    fn apply(self, workspace: &mut WorkspaceRecord) {
        if !workspace.layout_overridden {
            workspace.layout = self.layout;
        }
        if !workspace.master_ratio_overridden {
            workspace.master_ratio = self.master_ratio;
        }
        if !workspace.master_count_overridden {
            workspace.master_count = self.master_count;
        }
        self.apply_orientation(workspace);
    }

    pub(super) fn apply_orientation(self, workspace: &mut WorkspaceRecord) {
        if !workspace.master_position_overridden {
            workspace.master_position = self.master_position;
        }
        if !workspace.strip_direction_overridden {
            workspace.strip_direction = self.strip_direction;
        }
    }

    fn tiling_changed(self, workspace: &WorkspaceRecord) -> bool {
        let ratio = self.master_ratio != workspace.master_ratio;
        let position = self.master_position != workspace.master_position;
        self.layout != workspace.layout
            || match workspace.layout {
                LayoutKind::Tile | LayoutKind::Deck | LayoutKind::Centered => {
                    ratio || position || self.master_count != workspace.master_count
                }
                LayoutKind::Dwindle => ratio || position,
                LayoutKind::Columns => position,
                LayoutKind::Scrolling | LayoutKind::Grid | LayoutKind::Monocle => false,
            }
    }
}

impl DesktopState {
    fn global_workspace_layout(&self) -> ConfiguredWorkspaceLayout {
        ConfiguredWorkspaceLayout {
            layout: self.default_layout,
            master_ratio: self.default_master_ratio,
            master_count: self.default_master_count,
            master_position: self.default_master_position,
            strip_direction: self.scrolling.direction(),
        }
    }

    pub(super) fn configured_workspace_layout(
        &self,
        id: WorkspaceRef,
        bounds: Option<LayoutRect>,
    ) -> WorkspaceLayoutDefaults {
        self.global_workspace_layout()
            .resolve(self.workspace_overrides.layout_for(id), bounds)
    }

    pub(super) fn new_configured_workspace(
        &self,
        id: WorkspaceRef,
        bounds: Option<LayoutRect>,
    ) -> WorkspaceRecord {
        let defaults = self.configured_workspace_layout(id, bounds);
        WorkspaceRecord::new(
            id,
            defaults.layout,
            defaults.master_ratio,
            defaults.master_count,
            defaults.master_position,
            defaults.strip_direction,
        )
    }

    pub(crate) fn update_workspace_layouts(&mut self, update: WorkspaceLayoutUpdate) -> bool {
        let old_scrolling = self.scrolling;
        self.default_layout = update.layout.unwrap_or(self.default_layout);
        self.default_master_ratio = update.master_ratio.unwrap_or(self.default_master_ratio);
        self.default_master_count = update.master_count.unwrap_or(self.default_master_count);
        self.default_master_position = update
            .master_position
            .unwrap_or(self.default_master_position);
        self.scrolling = update.scrolling.unwrap_or(self.scrolling);
        let old_overrides = update
            .overrides
            .map(|rules| std::mem::replace(&mut self.workspace_overrides, rules));
        // resolve auto against the final struts before any retile can move the camera
        let (work_area_changes, output_style_changed) =
            self.update_work_area_policy(update.struts, update.output_overrides);
        let defaults = self.global_workspace_layout();
        let overrides = &self.workspace_overrides;

        let strip_placement_changed = old_scrolling.column_placement_changed(self.scrolling);
        let mut retile = Vec::new();
        for workspace in self.workspaces.iter_mut().chain(
            self.specials
                .iter_mut()
                .map(|special| &mut special.workspace),
        ) {
            let before = WorkspaceLayoutDefaults {
                layout: workspace.layout,
                master_ratio: workspace.master_ratio,
                master_count: workspace.master_count,
                master_position: workspace.master_position,
                strip_direction: workspace.strip_direction,
            };
            defaults
                .resolve(overrides.layout_for(workspace.id), workspace.last_bounds)
                .apply(workspace);
            let reveal = workspace.layout == LayoutKind::Scrolling
                && (strip_placement_changed || before.strip_direction != workspace.strip_direction);
            let style_changed = old_overrides.as_ref().is_some_and(|previous| {
                previous.style_for(workspace.id) != overrides.style_for(workspace.id)
            });
            if before.tiling_changed(workspace) || reveal || style_changed {
                retile.push((workspace.id, reveal));
            }
        }
        for (id, reveal) in &retile {
            self.retile_workspace(*id);
            if *reveal
                && let Some(focused) = self.workspace(*id).and_then(|workspace| workspace.focused)
            {
                self.reveal_view(focused);
            }
        }
        if let Some(changed) = &work_area_changes {
            for workspace in changed {
                if !retile.iter().any(|(id, _)| id == workspace) {
                    self.retile_workspace(*workspace);
                }
            }
        }
        if output_style_changed {
            self.retile_shown_workspaces();
        }
        !retile.is_empty()
            || work_area_changes.is_some()
            || (output_style_changed && !self.outputs.is_empty())
    }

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

    pub(crate) fn update_layout_styles(
        &mut self,
        gaps: Option<LayoutGaps>,
        border: Option<LayoutBorder>,
        layout_styles: Option<LayoutStyleOverrides>,
    ) -> bool {
        let mut changed = false;
        if let Some(gaps) = gaps
            && self.gaps != gaps
        {
            self.gaps = gaps;
            changed = true;
        }
        if let Some(border) = border
            && self.border != border
        {
            self.border = border;
            changed = true;
        }
        if let Some(styles) = layout_styles
            && self.layout_styles != styles
        {
            self.layout_styles = styles;
            changed = true;
        }
        if changed {
            let shown = self
                .outputs
                .iter()
                .filter_map(|output| output.workspace.map(WorkspaceRef::from))
                .chain(self.visible_special_ref())
                .collect::<Vec<_>>();
            for workspace in shown {
                self.retile_workspace(workspace);
            }
        }
        changed
    }

    #[cfg(test)]
    pub(crate) fn update_layout_config(
        &mut self,
        layout: Option<LayoutKind>,
        master_ratio: Option<MasterRatio>,
        master_position: Option<sweets_config::MasterPosition>,
        gaps: Option<LayoutGaps>,
        border: Option<LayoutBorder>,
        layout_styles: Option<LayoutStyleOverrides>,
    ) -> bool {
        let layout_changed = self.update_workspace_layouts(WorkspaceLayoutUpdate {
            layout,
            master_ratio,
            master_position,
            ..Default::default()
        });
        self.update_layout_styles(gaps, border, layout_styles) || layout_changed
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
            Some(sweets_config::MasterPosition::Right),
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
            Some(sweets_config::MasterPosition::Top),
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
