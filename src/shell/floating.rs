use sweets_config::FloatingGeometryPreset;

use super::ShellState;
use crate::desktop::FloatingPresetError;

impl ShellState {
    pub(crate) fn set_focused_floating_geometry(
        &mut self,
        preset: &FloatingGeometryPreset,
        pointer: Option<(f64, f64)>,
    ) -> bool {
        if self.tiled_resize.is_some() || self.floating_resize.is_some() {
            tracing::debug!("floating geometry preset refused an active resize");
            return false;
        }
        let Some((id, geometry)) = self.desktop.focused_floating_preset(preset, pointer) else {
            return false;
        };
        self.apply_floating_geometry(id, geometry)
    }

    pub(crate) fn set_view_floating_geometry(
        &mut self,
        id: crate::desktop::ViewId,
        preset: &FloatingGeometryPreset,
    ) -> Result<bool, FloatingPresetError> {
        if self.tiled_resize.is_some() || self.floating_resize.is_some() {
            return Err(FloatingPresetError::ActiveResize);
        }
        let Some(geometry) = self.desktop.floating_preset(id, preset, None)? else {
            return Ok(false);
        };
        Ok(self.apply_floating_geometry(id, geometry))
    }

    fn apply_floating_geometry(
        &mut self,
        id: crate::desktop::ViewId,
        geometry: crate::layout::LayoutRect,
    ) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.apply_floating_preset(id, geometry) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.reconfigure_popups_for_output();
        true
    }
}
