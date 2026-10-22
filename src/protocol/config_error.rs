use super::State;
use crate::notify::{
    ConfigErrorBarContent, ConfigErrorBarRequest, ConfigErrorBarResult, output_spec,
};

impl State {
    pub(crate) fn show_config_error(
        &mut self,
        content: ConfigErrorBarContent,
        style: &sweets_config::NotifyConfig,
    ) {
        if self.config_error_bars.show(content, style) {
            self.mode_indicator_outputs_changed();
            self.quit_confirmation.outputs_changed();
            self.bindings_overlay_bar_changed();
            self.switcher_overlay.bar_changed();
            self.redraw_requested = true;
        }
    }

    pub(crate) fn clear_config_error(&mut self) {
        if self.config_error_bars.clear() {
            self.mode_indicator_outputs_changed();
            self.quit_confirmation.outputs_changed();
            self.bindings_overlay_bar_changed();
            self.switcher_overlay.bar_changed();
            self.redraw_requested = true;
        }
    }

    pub(crate) fn dismiss_config_error(&mut self) {
        if self.config_error_bars.dismiss() {
            self.mode_indicator_outputs_changed();
            self.quit_confirmation.outputs_changed();
            self.bindings_overlay_bar_changed();
            self.switcher_overlay.bar_changed();
            self.redraw_requested = true;
        }
    }

    pub(crate) fn take_config_error_bar_request(&mut self) -> Option<ConfigErrorBarRequest> {
        let outputs = self
            .outputs
            .iter()
            .map(|output| {
                output_spec(
                    output.output.name(),
                    output.output.current_location(),
                    output.size,
                    output.output.current_scale().fractional_scale(),
                )
            })
            .collect();
        self.config_error_bars.take_render_request(outputs)
    }

    pub(crate) fn retry_config_error_bar_render(&mut self) {
        self.config_error_bars.retry_render();
    }

    pub(crate) fn apply_config_error_bar_result(&mut self, result: ConfigErrorBarResult) {
        if self.config_error_bars.apply(result) {
            // re-place adjacent overlays once the painted bar height is known
            self.mode_indicator_outputs_changed();
            self.quit_confirmation.outputs_changed();
            self.bindings_overlay_bar_changed();
            self.switcher_overlay.bar_changed();
            self.redraw_requested = true;
        }
    }
}
