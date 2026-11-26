use crate::{
    desktop::Direction,
    shell::{CoverPolicy, DirectionalFocusOutcome, ShellState},
};

impl ShellState {
    pub(in crate::shell) fn focus_overview_direction(
        &mut self,
        direction: Direction,
    ) -> DirectionalFocusOutcome {
        let tiles = self.overview_grid();
        let geometry = self.committed_tiled_geometry();
        let Some((tile, view)) = self.desktop.overview_focus_target(
            direction,
            &tiles,
            &geometry,
            self.focus_cross_monitor,
        ) else {
            tracing::debug!(?direction, "overview focus has no directional target");
            return DirectionalFocusOutcome {
                focus: None,
                moved: false,
            };
        };
        let mut focus = if self.desktop.selected_output_name() == Some(&tile.output_name) {
            None
        } else {
            self.focus_output_named(&tile.output_name)
        };
        if let Some(view) = view {
            focus = self
                .activate_toplevel_by_id(view, CoverPolicy::Exit)
                .1
                .or(focus);
        } else if !self.desktop.selected_output_shows(tile.workspace) {
            focus = self
                .switch_workspace(
                    tile.workspace,
                    sweets_config::WorkspaceShownElsewhere::Select,
                    None,
                )
                .focus
                .or(focus);
        }
        DirectionalFocusOutcome { focus, moved: true }
    }
}
