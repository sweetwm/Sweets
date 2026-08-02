use super::ShellState;

impl ShellState {
    pub(crate) fn update_layout_config(
        &mut self,
        layout: Option<sweets_config::LayoutKind>,
        master_percent: Option<u8>,
        gaps: Option<&sweets_config::GapsConfig>,
        border: Option<&sweets_config::BorderConfig>,
    ) -> bool {
        let visible_targets = self.visible_targets();
        let border_changed = border.is_some_and(|border| self.border != *border);
        if let Some(border) = border {
            self.border = *border;
        }
        if !self.desktop.update_layout_config(
            layout,
            master_percent.map(crate::layout::MasterRatio::new),
            gaps.map(crate::layout::LayoutGaps::from_config),
            border.map(crate::layout::LayoutBorder::from_config),
        ) {
            return border_changed;
        }
        self.finish_layout_update(visible_targets) || border_changed
    }

    fn visible_targets(&self) -> Vec<(crate::desktop::ViewId, Option<crate::layout::LayoutRect>)> {
        self.views
            .iter()
            .filter(|view| self.desktop.is_visible(view.id()))
            .map(|view| (view.id(), self.desktop.target(view.id())))
            .collect()
    }

    fn finish_layout_update(
        &mut self,
        visible_targets: Vec<(crate::desktop::ViewId, Option<crate::layout::LayoutRect>)>,
    ) -> bool {
        if self.sync_toplevel_configures() {
            self.reconfigure_popups_for_output();
        }
        visible_targets
            .into_iter()
            .any(|(view, previous)| self.desktop.target(view) != previous)
    }
}
