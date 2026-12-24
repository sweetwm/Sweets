use super::State;
use crate::{
    layout::{LayoutEdges, LayoutRect},
    notify::{ConfigErrorBarContent, ConfigErrorBarRequest, ConfigErrorBarResult, output_spec},
};

impl State {
    pub(crate) fn show_config_error(
        &mut self,
        content: ConfigErrorBarContent,
        style: &sweets_config::NotifyConfig,
    ) {
        if self.config_error_bars.show(content, style) {
            self.config_error_bar_changed();
        }
    }

    pub(crate) fn keep_config_error(
        &mut self,
        content: ConfigErrorBarContent,
        style: &sweets_config::NotifyConfig,
    ) {
        if self.config_error_bars.keep(content, style) {
            self.config_error_bar_changed();
        }
    }

    pub(crate) fn clear_config_error(&mut self) {
        if self.config_error_bars.clear() {
            self.config_error_bar_changed();
        }
    }

    pub(crate) fn dismiss_config_error(&mut self) {
        if self.config_error_bars.dismiss() {
            self.config_error_bar_changed();
        }
    }

    pub(crate) fn take_config_error_bar_request(&mut self) -> Option<ConfigErrorBarRequest> {
        self.config_error_bars.take_render_request()
    }

    pub(crate) fn retry_config_error_bar_render(&mut self) {
        self.config_error_bars.retry_render();
    }

    pub(crate) fn apply_config_error_bar_result(&mut self, result: ConfigErrorBarResult) {
        if self.config_error_bars.apply(result) {
            self.config_error_bar_changed();
        }
    }

    fn config_error_bar_changed(&mut self) {
        self.sync_layer_work_areas();
        self.overlay_bar_placement_changed();
        self.redraw_requested = true;
    }

    /// stacks the error bar inside layer-shell reservations, before user struts
    pub(super) fn work_areas_with_error_bar(
        &mut self,
        mut areas: Vec<(String, LayoutRect)>,
    ) -> Vec<(String, LayoutRect)> {
        if self.config_error_bars.is_open() {
            let specs = areas
                .iter()
                .filter(|(_, area)| area.size.0 > 0 && area.size.1 > 1)
                .filter_map(|(name, area)| {
                    let output = self
                        .outputs
                        .iter()
                        .find(|entry| entry.output.name() == *name)?;
                    Some(output_spec(
                        name.clone(),
                        area.location.into(),
                        area.size.into(),
                        output.output.current_scale().fractional_scale(),
                    ))
                })
                .collect();
            self.config_error_bars.set_outputs(specs);
        }

        for (name, area) in &mut areas {
            let (top, bottom) = self.overlay_bar_insets_on(name);
            if top == 0 && bottom == 0 {
                continue;
            }
            let Some(output) = self
                .outputs
                .iter()
                .find(|entry| entry.output.name() == *name)
            else {
                continue;
            };
            let output_top = output.output.current_location().y;
            let panel_top = area.location.1.saturating_sub(output_top);
            let panel_bottom = output
                .size
                .h
                .saturating_sub(panel_top)
                .saturating_sub(area.size.1);
            *area = LayoutEdges::new(
                top.saturating_sub(panel_top),
                bottom.saturating_sub(panel_bottom),
                0,
                0,
            )
            .inset(*area);
        }
        areas
    }

    pub(super) fn overlay_bar_placement_changed(&mut self) {
        self.mode_indicator.bar_changed();
        self.quit.bar_changed();
        self.bindings_overlay_bar_changed();
        self.switcher_overlay.bar_changed();
    }
}
