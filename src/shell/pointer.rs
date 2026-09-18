use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};

use crate::layout::LayoutRect;

use super::ShellState;

const RESTORE_EDGE_INSET: f64 = 0.001;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct NormalizedPointerPosition {
    x: f64,
    y: f64,
}

impl NormalizedPointerPosition {
    fn capture(outer: LayoutRect, location: Point<f64, Logical>) -> Option<Self> {
        let width = f64::from(outer.size.0);
        let height = f64::from(outer.size.1);
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let x = location.x - f64::from(outer.location.0);
        let y = location.y - f64::from(outer.location.1);
        if x < 0.0 || y < 0.0 || x >= width || y >= height {
            return None;
        }
        Some(Self {
            x: x / width,
            y: y / height,
        })
    }

    fn restore(self, outer: LayoutRect) -> Option<Point<f64, Logical>> {
        let width = f64::from(outer.size.0);
        let height = f64::from(outer.size.1);
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let x = (self.x * width).clamp(0.0, (width - RESTORE_EDGE_INSET).max(0.0));
        let y = (self.y * height).clamp(0.0, (height - RESTORE_EDGE_INSET).max(0.0));
        Some(
            (
                f64::from(outer.location.0) + x,
                f64::from(outer.location.1) + y,
            )
                .into(),
        )
    }
}

impl ShellState {
    pub(crate) fn remember_toplevel_pointer_position(
        &mut self,
        root: &WlSurface,
        location: Point<f64, Logical>,
    ) {
        let Some(index) = self
            .views
            .iter()
            .position(|view| view.root_surface() == root)
        else {
            return;
        };
        let Some(outer) = self
            .window_visual_frame(self.views[index].id())
            .map(|frame| frame.geometry().outer())
        else {
            return;
        };
        if let Some(position) = NormalizedPointerPosition::capture(outer, location) {
            self.views[index].pointer_position = Some(position);
        }
    }

    pub(crate) fn focused_toplevel_pointer_location(
        &self,
        behavior: sweets_config::FollowFocusBehavior,
    ) -> Option<Point<f64, Logical>> {
        let focused = self.desktop.focused()?;
        if !self.desktop.is_visible(focused) {
            return None;
        }
        // on a strip the focus action itself pans the view, so the held
        // presentation is the source it is travelling from
        let outer = if self.desktop.focused_is_on_a_strip() {
            self.desktop.target(focused)?
        } else {
            self.presented_target(focused)?.0
        };
        self.toplevel_pointer_location(focused, outer, behavior)
    }

    pub(crate) fn focused_new_toplevel_pointer_location(&self) -> Option<Point<f64, Logical>> {
        let focused = self.desktop.focused()?;
        if !self.desktop.is_visible(focused) {
            return None;
        }
        let (outer, content) = self.presented_target(focused)?;
        let rendered = self
            .views
            .iter()
            .find(|view| view.id() == focused)
            .and_then(|view| view.committed_outer_rect(outer, content))
            .unwrap_or(outer);
        NormalizedPointerPosition { x: 0.5, y: 0.5 }.restore(rendered)
    }

    pub(crate) fn workspace_pointer_location(
        &self,
        behavior: sweets_config::FollowFocusBehavior,
    ) -> Option<Point<f64, Logical>> {
        if let Some(focused) = self
            .desktop
            .focused()
            .filter(|id| self.desktop.is_visible(*id))
            && let Some(outer) = self.desktop.target(focused)
        {
            return self.toplevel_pointer_location(focused, outer, behavior);
        }
        self.selected_output_center()
    }

    /// the logical centre of the selected output
    pub(crate) fn selected_output_center(&self) -> Option<Point<f64, Logical>> {
        NormalizedPointerPosition { x: 0.5, y: 0.5 }.restore(self.desktop.selected_output_bounds()?)
    }

    fn toplevel_pointer_location(
        &self,
        view_id: crate::desktop::ViewId,
        outer: LayoutRect,
        behavior: sweets_config::FollowFocusBehavior,
    ) -> Option<Point<f64, Logical>> {
        if behavior == sweets_config::FollowFocusBehavior::Remember
            && let Some(location) = self
                .views
                .iter()
                .find(|view| view.id() == view_id)
                .and_then(|view| view.pointer_position)
                .and_then(|position| position.restore(outer))
        {
            return Some(location);
        }
        NormalizedPointerPosition { x: 0.5, y: 0.5 }.restore(outer)
    }
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Point};

    use super::NormalizedPointerPosition;
    use crate::layout::LayoutRect;

    #[test]
    fn normalized_pointer_position_survives_move_and_resize() {
        let source = LayoutRect::new((100, 200), (400, 200));
        let point: Point<f64, Logical> = (200.0, 250.0).into();
        let position = NormalizedPointerPosition::capture(source, point)
            .expect("point inside source geometry should be captured");

        let destination = LayoutRect::new((1_000, 400), (800, 400));
        assert_eq!(position.restore(destination), Some((1_200.0, 500.0).into()));
        assert!(
            NormalizedPointerPosition::capture(source, (500.0, 250.0).into()).is_none(),
            "the exclusive far edge must not be remembered"
        );
    }
}
