use super::{DesktopState, StripGesture};
use crate::desktop::WorkspaceRef;
use crate::layout::{LayoutRect, StripAxes};

impl StripGesture {
    pub(crate) fn same_lane(self, other: Self) -> bool {
        self.workspace == other.workspace
            && self.bounds == other.bounds
            && self.direction == other.direction
    }
}

impl DesktopState {
    pub(crate) fn drag_strip(&self, output: &str) -> Option<(StripGesture, StripAxes)> {
        if !self.scrolling.drag_edge_scroll() {
            return None;
        }
        let workspace = self
            .outputs
            .iter()
            .find(|record| record.name == output)?
            .workspace?;
        let workspace = WorkspaceRef::Numbered(workspace);
        let record = self.workspace(workspace)?;
        if record.layout != crate::layout::LayoutKind::Scrolling {
            return None;
        }
        let gesture = record.scroll_camera?.drag_gesture(workspace);
        if self.views.iter().any(|view| {
            view.workspace == gesture.workspace && self.is_covering(view.id) && !view.minimized
        }) {
            return None;
        }
        Some((gesture, StripAxes::new(gesture.direction)))
    }

    pub(crate) fn strip_can_pan(&self, gesture: StripGesture, delta: i32) -> bool {
        let Some(record) = self.workspace(gesture.workspace) else {
            return false;
        };
        if record.last_bounds != Some(gesture.bounds)
            || self.strip_direction(gesture.workspace) != gesture.direction
        {
            return false;
        }
        record
            .scroll_camera
            .is_some_and(|camera| camera.can_pan(delta))
    }

    pub(crate) fn drag_strip_bounds(&self, output: &str) -> Option<LayoutRect> {
        self.output_bounds(output)
    }
}
