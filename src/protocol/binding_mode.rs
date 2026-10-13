use tracing::{debug, info};

use super::State;
use crate::notify::{IndicatorOutputSpec, ModeIndicatorRequest, ModeIndicatorResult, output_spec};

/// why the active binding set changed, so a mode a user cannot leave by hand
/// can be traced to whichever escape hatch rescued them
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BindingModeReset {
    SessionLock,
    ConfigReload,
    Control,
}

impl BindingModeReset {
    const fn reason(self) -> &'static str {
        match self {
            Self::SessionLock => "session lock",
            Self::ConfigReload => "configuration reload",
            Self::Control => "sweets msg",
        }
    }
}

impl State {
    /// name of the active binding mode, absent while the default set is active
    pub(crate) fn binding_mode(&self) -> Option<&str> {
        self.input.binding_mode()
    }

    /// selects one binding set from a matched `mode` action
    pub(crate) fn set_binding_mode(&mut self, index: sweets_config::BindingModeIndex) {
        if !self.input.set_binding_mode(index) {
            return;
        }
        self.announce_binding_mode();
    }

    /// returns to the default set. This is the escape hatch a mode whose own
    /// exit binding is wrong is left by, so every path into it is recorded
    pub(crate) fn reset_binding_mode(&mut self, reset: BindingModeReset) -> bool {
        self.window_cycle = None;
        let Some(left) = self.input.binding_mode().map(str::to_owned) else {
            // already the default set, so a reset is silent rather than noise
            // on every lock and reload
            return false;
        };
        if !self.input.reset_binding_mode() {
            return false;
        }
        info!(
            mode = left.as_str(),
            reason = reset.reason(),
            "left binding mode"
        );
        self.announce_binding_mode();
        true
    }

    /// a reload replaces the indicator's appearance without leaving the mode,
    /// because a restyle is not a mode change
    pub(crate) fn replace_mode_indicator_config(
        &mut self,
        style: &sweets_config::ModeIndicatorConfig,
    ) {
        if self.mode_indicator.replace_style(style) {
            self.redraw_requested = true;
        }
    }

    fn announce_binding_mode(&mut self) {
        self.window_cycle = None;
        self.clear_quit_confirmation();
        self.cancel_recent_windows(crate::switcher::SwitcherCancel::BindingMode);
        let mode = self.input.binding_mode().map(str::to_owned);
        match mode.as_deref() {
            Some(mode) => debug!(mode, "entered binding mode"),
            None => debug!("returned to the default binding set"),
        }
        if self.mode_indicator.show(mode.as_deref()) {
            self.redraw_requested = true;
        }
        self.refresh_bindings_overlay_content();
    }

    /// output topology or scale changed, or a config-error bar appeared over
    /// the edge a top-anchored indicator is measured from
    pub(crate) fn mode_indicator_outputs_changed(&mut self) {
        self.mode_indicator.outputs_changed();
    }

    pub(crate) fn take_mode_indicator_request(&mut self) -> Option<ModeIndicatorRequest> {
        let outputs = self.inset_output_specs();
        self.mode_indicator.take_render_request(outputs)
    }

    /// every output with the height the config-error bar takes at its top
    pub(crate) fn inset_output_specs(&self) -> Vec<IndicatorOutputSpec> {
        self.outputs
            .iter()
            .map(|output| {
                let name = output.output.name();
                let top_inset = self.config_error_bars.height_on(&name);
                IndicatorOutputSpec {
                    output: output_spec(
                        name,
                        output.output.current_location(),
                        output.size,
                        output.output.current_scale().fractional_scale(),
                    ),
                    top_inset,
                }
            })
            .collect()
    }

    pub(crate) fn retry_mode_indicator_render(&mut self) {
        self.mode_indicator.retry_render();
    }

    pub(crate) fn apply_mode_indicator_result(&mut self, result: ModeIndicatorResult) {
        if self.mode_indicator.apply(result) {
            self.redraw_requested = true;
        }
    }
}
