use smithay::{
    reexports::wayland_server::Client,
    xwayland::{XWaylandClientData, xwm::settings::Value},
};
use tracing::{debug, info, warn};

use super::super::State;

const BASE_DPI: f64 = 96.0;
const XSETTINGS_DPI_SCALE: f64 = 1024.0;
const MAX_X11_CLIENT_SCALE: f64 = 2.0;

impl State {
    /// freezes one global X11 density for the lifetime of this XWM generation.
    pub(crate) fn prepare_x11_client(&mut self, client: &Client) -> f64 {
        let scale = stable_client_scale(
            self.outputs
                .iter()
                .map(|output| output.output.current_scale().fractional_scale()),
        );
        let Some(data) = client.get_data::<XWaylandClientData>() else {
            warn!("XWayland client is missing Smithay's compositor state");
            return 1.0;
        };
        data.compositor_state.set_client_scale(scale);
        // xWayland may bind wl_output and zxdg_output_v1 before its XWM socket
        // becomes ready. Republish the unchanged output state so Smithay also
        // sends the newly selected client-scale coordinate plane to those
        // existing resources before X11 windows can map.
        for output in &self.outputs {
            output.output.change_current_state(None, None, None, None);
        }
        self.x11_client_scale = scale;
        info!(
            scale,
            dpi = BASE_DPI * scale,
            "selected stable X11 global scale from active output density"
        );
        scale
    }

    pub(in crate::protocol) fn sync_x11_output_policy(&mut self) {
        let preferred = self
            .x11_primary_output
            .as_ref()
            .and_then(|selector| self.shell.output_matching(selector));
        if self.x11_primary_output.is_some() && preferred.is_none() {
            debug!(preference = ?self.x11_primary_output, "XWayland primary target unavailable; using selected output");
        }
        let selected = preferred.or_else(|| self.shell.selected_output_name());
        let output = selected.and_then(|name| {
            self.outputs
                .iter()
                .find(|output| output.output.name() == name)
                .map(|output| output.output.clone())
        });
        let Some(xwm) = self.xwm.as_mut() else {
            return;
        };
        if let Err(error) = xwm.set_randr_primary_output(output.as_ref()) {
            debug!(%error, ?selected, "XWayland RandR primary output is not ready yet");
            return;
        }
        // Smithay queues the write; its getter flushes the same connection.
        match xwm.get_randr_primary_output() {
            Ok(actual) => debug!(
                ?selected,
                ?actual,
                "published XWayland RandR primary output"
            ),
            Err(error) => {
                debug!(%error, ?selected, "could not verify XWayland RandR primary output")
            }
        }
    }

    pub(crate) fn replace_x11_primary_output(
        &mut self,
        selector: Option<&sweets_config::MonitorSelector>,
    ) {
        self.x11_primary_output = selector.cloned();
        self.sync_x11_output_policy();
    }

    pub(crate) fn reassert_x11_primary_output(&mut self) {
        self.sync_x11_output_policy();
    }

    pub(in crate::protocol) fn sync_x11_settings(&mut self) {
        let (theme, logical_cursor_size) = self.cursor_theme.x11_settings();
        let cursor_size = (f64::from(logical_cursor_size) * self.x11_client_scale)
            .round()
            .clamp(1.0, f64::from(i32::MAX)) as i32;
        let dpi = (BASE_DPI * self.x11_client_scale * XSETTINGS_DPI_SCALE)
            .round()
            .clamp(1.0, f64::from(i32::MAX)) as i32;
        let settings = [
            ("Xft/DPI".to_owned(), Value::Integer(dpi)),
            (
                "Gtk/CursorThemeName".to_owned(),
                Value::String(theme.to_owned()),
            ),
            (
                "Gtk/CursorThemeSize".to_owned(),
                Value::Integer(cursor_size),
            ),
        ];
        let Some(xwm) = self.xwm.as_mut() else {
            return;
        };
        if let Err(error) = xwm.set_xsettings(settings.into_iter()) {
            warn!(%error, "failed to publish bounded XWayland settings");
        }
    }
}

fn stable_client_scale(scales: impl IntoIterator<Item = f64>) -> f64 {
    scales
        .into_iter()
        .filter(|scale| scale.is_finite() && *scale > 0.0)
        .fold(1.0_f64, f64::max)
        .clamp(1.0, MAX_X11_CLIENT_SCALE)
}

#[cfg(test)]
mod tests {
    use super::stable_client_scale;

    #[test]
    fn stable_x11_scale_uses_highest_density_without_unbounded_buffers() {
        assert_eq!(stable_client_scale([1.0, 1.5, 1.5]), 1.5);
        assert_eq!(stable_client_scale([0.75, 1.0]), 1.0);
        assert_eq!(stable_client_scale([1.0, 3.0]), 2.0);
        assert_eq!(stable_client_scale([f64::NAN, f64::INFINITY]), 1.0);
    }
}
