use super::ShellState;

#[derive(Clone, Debug, Default)]
pub(crate) struct LayoutConfigUpdate<'a> {
    pub(crate) layout: Option<sweets_config::LayoutKind>,
    pub(crate) maximize_mode: Option<sweets_config::MaximizeMode>,
    pub(crate) master_percent: Option<u8>,
    pub(crate) master_position: Option<sweets_config::MasterPosition>,
    pub(crate) master_count: Option<sweets_config::MasterCount>,
    pub(crate) center_when_single_stack: Option<bool>,
    pub(crate) gaps: Option<&'a sweets_config::GapsConfig>,
    pub(crate) struts: Option<sweets_config::Edges>,
    pub(crate) border: Option<&'a sweets_config::BorderConfig>,
    pub(crate) layout_styles: Option<sweets_config::LayoutStylesConfig>,
    pub(crate) tabs: Option<sweets_config::TabsConfig>,
    pub(crate) scrolling: Option<sweets_config::ScrollingConfig>,
    pub(crate) output_overrides: Option<crate::desktop::OutputOverrides>,
    pub(crate) workspace_overrides: Option<crate::desktop::WorkspaceOverrides>,
}

impl ShellState {
    pub(crate) fn replace_window_config(&mut self, config: sweets_config::WindowConfig) {
        if self.window.modal_parent().dim() != config.modal_parent().dim() {
            for view in &mut self.views {
                view.opacity_fade.forget();
            }
        }
        self.window = config;
    }

    pub(crate) fn replace_new_window(&mut self, placement: sweets_config::NewWindowPlacement) {
        self.desktop.replace_new_window(placement);
    }

    pub(crate) fn replace_reorder_ratio(&mut self, ratio: sweets_config::ReorderRatio) {
        self.desktop.replace_reorder_ratio(ratio);
    }

    pub(crate) fn replace_floating_placement(
        &mut self,
        placement: sweets_config::FloatingPlacement,
    ) {
        self.desktop.replace_floating_placement(placement);
    }

    pub(crate) fn replace_floating_step(&mut self, step: u16) {
        self.desktop.replace_floating_step(step);
    }

    pub(crate) fn replace_gaps_step(&mut self, step: u16) {
        self.desktop.replace_gaps_step(step);
    }

    pub(crate) fn replace_layout_cycle(&mut self, cycle: &[sweets_config::LayoutKind]) {
        self.desktop.replace_layout_cycle(cycle);
    }

    pub(crate) fn replace_workspace_move_follow(&mut self, follow: bool) {
        self.workspace_move_follow = follow;
    }

    pub(crate) fn replace_exit_cover_on_open(&mut self, policy: sweets_config::ExitCoverOnOpen) {
        self.exit_cover_on_open = policy;
    }

    pub(crate) fn replace_workspace_back_and_forth(&mut self, enabled: bool) {
        self.workspace_back_and_forth = enabled;
    }

    pub(crate) fn replace_workspace_wrap(&mut self, enabled: bool) {
        self.workspace_wrap = enabled;
    }

    pub(crate) fn replace_workspace_skip_empty(&mut self, enabled: bool) {
        self.workspace_skip_empty = enabled;
    }

    pub(crate) fn replace_focus_cross_monitor(&mut self, enabled: bool) {
        self.focus_cross_monitor = enabled;
    }

    pub(crate) fn replace_focus_direction_only_overlap(&mut self, enabled: bool) {
        self.desktop.replace_focus_direction_only_overlap(enabled);
    }

    pub(crate) fn replace_move_cross_monitor(&mut self, enabled: bool) {
        self.move_cross_monitor = enabled;
    }

    pub(crate) fn replace_drag_toggle_floating(&mut self, enabled: bool) {
        self.drag_toggle_floating = enabled;
    }

    pub(crate) fn replace_drag_center_cursor(&mut self, enabled: bool) {
        self.drag_center_cursor = enabled;
    }

    pub(crate) fn replace_border_resize(&mut self, policy: sweets_config::BorderResize) {
        self.border_resize = policy;
    }

    /// installs the output level of the style chain outside a configuration reload
    pub(crate) fn replace_output_overrides(
        &mut self,
        overrides: crate::desktop::OutputOverrides,
    ) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.replace_output_overrides(overrides) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        if self.sync_toplevel_configures() {
            self.reconfigure_popups_for_output();
        }
        true
    }

    pub(crate) fn replace_startup_focus_output(&mut self, output: Option<String>) {
        self.desktop.replace_startup_focus_output(output);
    }

    pub(crate) fn replace_snap(&mut self, snap: sweets_config::SnapConfig) {
        self.desktop.replace_snap(snap);
    }

    pub(crate) fn replace_workspace_mode(&mut self, mode: sweets_config::WorkspaceMode) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.replace_workspace_mode(mode) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        if self.sync_toplevel_configures() {
            self.reconfigure_popups_for_output();
        }
        true
    }

    pub(crate) fn replace_workspace_count(&mut self, count: u8) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.replace_workspace_count(count) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        if self.sync_toplevel_configures() {
            self.reconfigure_popups_for_output();
        }
        true
    }

    pub(crate) fn update_layout_config(&mut self, update: LayoutConfigUpdate<'_>) -> bool {
        let LayoutConfigUpdate {
            layout,
            maximize_mode,
            master_percent,
            master_position,
            master_count,
            center_when_single_stack,
            gaps,
            struts,
            border,
            layout_styles,
            scrolling,
            tabs,
            output_overrides,
            workspace_overrides,
        } = update;
        let tabs_changed = tabs.is_some();
        let tab_edge = |desktop: &crate::desktop::DesktopState, id| {
            if tabs_changed {
                desktop.tab_bar(id).map(|bar| bar.reservation.position)
            } else {
                None
            }
        };
        let visible_targets = self
            .views
            .iter()
            .filter(|view| self.desktop.is_visible(view.id()))
            .map(|view| {
                (
                    view.id(),
                    self.desktop.target(view.id()),
                    self.desktop.content_target(view.id()),
                    self.desktop.is_maximized_to_edges(view.id()),
                    tab_edge(&self.desktop, view.id()),
                    self.desktop
                        .target(view.id())
                        .map(|outer| self.effective_corner_radius(view.id(), outer)),
                )
            })
            .collect::<Vec<_>>();
        let visible_order = self.desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        let border_changed = border.is_some_and(|border| self.border != *border);
        if let Some(border) = border {
            self.border = *border;
        }
        if border_changed {
            self.forget_border_fades();
        }
        self.capture_resize_presentation();
        let mut desktop_changed =
            self.desktop
                .update_workspace_layouts(crate::desktop::WorkspaceLayoutUpdate {
                    layout,
                    master_ratio: master_percent.map(crate::layout::MasterRatio::new),
                    master_position,
                    master_count: master_count.map(crate::layout::MasterCount::from),
                    scrolling,
                    overrides: workspace_overrides,
                    struts: struts.map(crate::layout::LayoutEdges::from_config),
                    output_overrides,
                });
        desktop_changed |= self.desktop.update_layout_styles(
            gaps.map(crate::layout::LayoutGaps::from_config),
            border.map(crate::layout::LayoutBorder::from_config),
            layout_styles.map(crate::layout::LayoutStyleOverrides::from_config),
        );
        if let Some(mode) = maximize_mode {
            desktop_changed |= self.desktop.replace_maximize_mode(mode);
        }
        if let Some(tabs) = tabs {
            desktop_changed |= self.desktop.replace_tabs(tabs);
        }
        if let Some(enabled) = center_when_single_stack {
            desktop_changed |= self.desktop.replace_center_when_single_stack(enabled);
        }
        if !desktop_changed {
            self.finish_resize_transactions();
            return border_changed;
        }
        let visible_layout_changed = visible_targets.into_iter().any(
            |(
                view,
                previous_outer,
                previous_content,
                previous_edges,
                previous_tab_edge,
                previous_radius,
            )| {
                let current_outer = self.desktop.target(view);
                current_outer != previous_outer
                    || self.desktop.content_target(view) != previous_content
                    || self.desktop.is_maximized_to_edges(view) != previous_edges
                    || tab_edge(&self.desktop, view) != previous_tab_edge
                    || current_outer.map(|outer| self.effective_corner_radius(view, outer))
                        != previous_radius
            },
        ) || self.desktop.stacking_top_to_bottom().ne(visible_order);
        self.stage_resize_transaction();
        if self.sync_toplevel_configures() {
            self.reconfigure_popups_for_output();
        }
        visible_layout_changed || border_changed
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        desktop::{OutputDescriptor, OutputIdentity, ResizeDirection, StackingClass, WorkspaceId},
        layout::LayoutRect,
        shell::ShellState,
    };
    use sweets_config::GapsTarget;

    #[test]
    fn a_cleared_override_is_visible_only_when_a_shown_window_changes() {
        let mut shell = ShellState::default();
        shell.desktop.sync_outputs(vec![OutputDescriptor::new(
            OutputIdentity::new("test", "", "", ""),
            "test".to_owned(),
            LayoutRect::new((0, 0), (1_000, 800)),
        )]);
        let switch = |shell: &mut ShellState, number| {
            let workspace = WorkspaceId::from_number(number).expect("workspace");
            assert!(shell.desktop.switch_workspace(workspace));
        };
        let grow = |shell: &mut ShellState| {
            assert!(
                shell
                    .desktop
                    .change_gaps(GapsTarget::Outer, ResizeDirection::Grow)
            );
        };
        assert_eq!(shell.clear_runtime_overrides(), None, "nothing to clear");
        grow(&mut shell);
        assert_eq!(shell.clear_runtime_overrides(), Some(false), "no window");

        let lower = shell.desktop.create_view(true).expect("first window");
        assert!(shell.desktop.map_view(lower));
        let upper = shell.desktop.create_view(true).expect("second window");
        assert!(shell.desktop.map_view(upper));
        let raise = |shell: &mut ShellState| {
            assert!(
                shell
                    .desktop
                    .toggle_stacking_override(lower, StackingClass::Above)
            );
        };
        raise(&mut shell);
        assert_eq!(shell.clear_runtime_overrides(), Some(true), "stacking");
        raise(&mut shell);
        switch(&mut shell, 2);
        assert_eq!(shell.clear_runtime_overrides(), Some(false), "hidden order");

        let tiled = shell.desktop.create_view(false).expect("tiled window");
        assert!(shell.desktop.map_view(tiled));
        grow(&mut shell);
        assert_eq!(shell.clear_runtime_overrides(), Some(true), "gaps");
        grow(&mut shell);
        switch(&mut shell, 1);
        assert_eq!(shell.clear_runtime_overrides(), Some(false), "hidden gaps");
        assert_eq!(shell.clear_runtime_overrides(), None, "all cleared");
    }
}
