use super::ShellState;
use crate::{
    desktop::StripGesture,
    layout::{LayoutRect, StripAxes},
};

impl ShellState {
    pub(crate) fn window_is_dragged(&self, id: crate::desktop::ViewId) -> bool {
        self.desktop.dragged_view() == Some(id)
    }
    pub(crate) fn drag_strip(&self, output: &str) -> Option<(StripGesture, StripAxes, LayoutRect)> {
        if !self.pointer_strip_available(output) {
            return None;
        }
        let (gesture, axes) = self.desktop.drag_strip(output)?;
        Some((gesture, axes, self.desktop.output_bounds(output)?))
    }

    pub(crate) fn pointer_strip(&self, output: &str) -> Option<(StripGesture, StripAxes)> {
        self.pointer_strip_available(output)
            .then(|| self.desktop.pointer_strip(output))
            .flatten()
    }

    fn pointer_strip_available(&self, output: &str) -> bool {
        !(self.overview_open()
            || self.overview_presented()
            || self.special_workspace_output_name() == Some(output)
            || self.window_move_paces_output(output)
            || self.window_resize_paces_output(output))
    }

    pub(crate) fn strip_can_pan(&self, gesture: StripGesture, delta: i32) -> bool {
        self.desktop.strip_can_pan(gesture, delta)
    }

    pub(crate) fn pan_drag_strip(&mut self, gesture: StripGesture, delta: i32) -> bool {
        self.pan_strip(gesture, f64::from(delta), true)
    }

    pub(crate) fn pan_pointer_strip(&mut self, gesture: StripGesture, displacement: f64) -> bool {
        self.pan_strip(gesture, displacement, false)
    }

    fn pan_strip(&mut self, gesture: StripGesture, displacement: f64, window_drop: bool) -> bool {
        if !self.desktop.strip_gesture_would_pan(gesture, displacement) {
            return false;
        }
        self.capture_resize_presentation();
        if window_drop {
            self.retain_drag_strip(gesture);
        }
        if !self.desktop.update_strip_gesture(gesture, displacement) {
            self.finish_resize_transactions();
            return false;
        }
        self.pending_layout_reposition =
            super::super::relayout::LayoutRepositionPolicy::DirectManipulation;
        self.stage_resize_transaction();
        true
    }
}
