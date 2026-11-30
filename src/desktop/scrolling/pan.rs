use sweets_config::CycleDirection;
use tracing::debug;

use super::{DesktopState, StripGesture, camera::ScrollCamera};
use crate::desktop::WorkspaceRef;
use crate::layout::StripAxes;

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
        self.pointer_strip(output)
    }

    pub(crate) fn pointer_strip(&self, output: &str) -> Option<(StripGesture, StripAxes)> {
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
        let gesture = record.scroll_camera?.pan_gesture(workspace);
        if self.views.iter().any(|view| {
            view.workspace == gesture.workspace && self.is_covering(view.id) && !view.minimized
        }) {
            return None;
        }
        Some((gesture, StripAxes::new(gesture.direction)))
    }

    pub(crate) fn strip_can_pan(&self, gesture: StripGesture, delta: i32) -> bool {
        self.strip_gesture_camera(gesture)
            .is_some_and(|camera| camera.can_pan(delta))
    }

    pub(crate) fn strip_gesture_would_pan(&self, gesture: StripGesture, displacement: f64) -> bool {
        gesture
            .viewport_after(displacement)
            .is_some_and(|requested| {
                self.strip_gesture_camera(gesture)
                    .is_some_and(|camera| camera.would_pan_to(requested))
            })
    }

    fn strip_gesture_camera(&self, gesture: StripGesture) -> Option<ScrollCamera> {
        let record = self.workspace(gesture.workspace)?;
        if record.last_bounds != Some(gesture.bounds)
            || self.strip_direction(gesture.workspace) != gesture.direction
        {
            return None;
        }
        record.scroll_camera
    }

    pub(crate) fn plan_strip_step(&self, direction: CycleDirection) -> Option<StripGesture> {
        let Some(workspace) = self.selected_workspace_id() else {
            debug!("strip step refused: no selected workspace");
            return None;
        };
        let record = self.column_action_workspace(workspace)?;
        let Some(camera) = record.scroll_camera else {
            debug!("strip step refused: the workspace has no scrolling columns");
            return None;
        };
        let delta = match direction {
            CycleDirection::Next => 1,
            CycleDirection::Previous => -1,
        };
        let gesture = camera.pan_gesture(workspace);
        if !self.strip_can_pan(gesture, delta) {
            debug!(?direction, "strip step kept the viewport at the strip end");
            return None;
        }
        Some(gesture)
    }

    pub(crate) fn step_strip(&mut self, gesture: StripGesture, direction: CycleDirection) -> bool {
        self.pan_strip_to(gesture, |strip| {
            strip.step_start(gesture.viewport, direction)
        })
    }
}
