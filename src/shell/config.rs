use super::ShellState;

impl ShellState {
    pub(crate) fn replace_window_config(&mut self, config: sweets_config::WindowConfig) {
        self.window = config;
    }

    pub(crate) fn replace_new_window(&mut self, placement: sweets_config::NewWindowPlacement) {
        self.desktop.replace_new_window(placement);
    }

    pub(crate) fn replace_reorder_ratio(&mut self, ratio: sweets_config::ReorderRatio) {
        self.desktop.replace_reorder_ratio(ratio);
    }

    pub(crate) fn replace_layout_cycle(&mut self, cycle: &[sweets_config::LayoutKind]) {
        self.desktop.replace_layout_cycle(cycle);
    }

    pub(crate) fn replace_workspace_move_follow(&mut self, follow: bool) {
        self.workspace_move_follow = follow;
    }

    pub(crate) fn replace_focus_cross_monitor(&mut self, enabled: bool) {
        self.focus_cross_monitor = enabled;
    }

    pub(crate) fn replace_move_cross_monitor(&mut self, enabled: bool) {
        self.move_cross_monitor = enabled;
    }

    pub(crate) fn replace_drag_center_cursor(&mut self, enabled: bool) {
        self.drag_center_cursor = enabled;
    }

    pub(crate) fn replace_animation_config(
        &mut self,
        config: sweets_config::AnimationsConfig,
    ) -> bool {
        let master_was_enabled = self.animation_config.enabled();
        let master_is_enabled = config.enabled();
        let move_was_enabled = master_was_enabled
            && self.animation_config.window_move().enabled()
            && !self.animation_config.window_move().duration().is_zero();
        let move_is_enabled = master_is_enabled
            && config.window_move().enabled()
            && !config.window_move().duration().is_zero();
        let resize_was_enabled = master_was_enabled
            && self.animation_config.window_resize().enabled()
            && !self.animation_config.window_resize().duration().is_zero();
        let resize_is_enabled = master_is_enabled
            && config.window_resize().enabled()
            && !config.window_resize().duration().is_zero();
        let open_was_enabled = master_was_enabled
            && self.animation_config.window_open().enabled()
            && !self.animation_config.window_open().duration().is_zero();
        let open_is_enabled = master_is_enabled
            && config.window_open().enabled()
            && !config.window_open().duration().is_zero();
        let close_was_enabled = master_was_enabled
            && self.animation_config.window_close().enabled()
            && !self.animation_config.window_close().duration().is_zero();
        let close_is_enabled = master_is_enabled
            && config.window_close().enabled()
            && !config.window_close().duration().is_zero();
        self.animation_config = config;
        let mut settled = false;
        if move_was_enabled && !move_is_enabled {
            settled |= self
                .animations
                .settle_family(crate::animation::AnimationFamily::Move);
        }
        if resize_was_enabled && !resize_is_enabled {
            settled |= self
                .animations
                .settle_family(crate::animation::AnimationFamily::Resize);
        }
        if open_was_enabled && !open_is_enabled {
            settled |= self
                .animations
                .settle_family(crate::animation::AnimationFamily::Open);
        }
        if close_was_enabled && !close_is_enabled {
            for closing in &mut self.closing_presentations {
                closing.disable_animation();
            }
            settled |= self
                .animations
                .settle_family(crate::animation::AnimationFamily::Close);
        }
        settled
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

    pub(crate) fn update_layout_config(
        &mut self,
        layout: Option<sweets_config::LayoutKind>,
        master_percent: Option<u8>,
        master_position: Option<sweets_config::MasterPosition>,
        gaps: Option<&sweets_config::GapsConfig>,
        border: Option<&sweets_config::BorderConfig>,
        layout_styles: Option<sweets_config::LayoutStylesConfig>,
    ) -> bool {
        let visible_targets = self
            .views
            .iter()
            .filter(|view| self.desktop.is_visible(view.id()))
            .map(|view| {
                (
                    view.id(),
                    self.desktop.target(view.id()),
                    self.desktop.content_target(view.id()),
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
        self.capture_resize_presentation();
        if !self.desktop.update_layout_config(
            layout,
            master_percent.map(crate::layout::MasterRatio::new),
            master_position.map(crate::layout::MasterPosition::from),
            gaps.map(crate::layout::LayoutGaps::from_config),
            border.map(crate::layout::LayoutBorder::from_config),
            layout_styles.map(crate::layout::LayoutStyleOverrides::from_config),
        ) {
            self.finish_resize_transactions();
            return border_changed;
        }
        let visible_layout_changed = visible_targets.into_iter().any(
            |(view, previous_outer, previous_content, previous_radius)| {
                let current_outer = self.desktop.target(view);
                current_outer != previous_outer
                    || self.desktop.content_target(view) != previous_content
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
