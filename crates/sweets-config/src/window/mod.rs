pub(crate) mod lua;

use crate::{ViewDim, ViewOpacity};

/// Per-window compositor appearance.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WindowConfig {
    corner_radius: CornerRadius,
    opacity: ViewOpacity,
    unfocused_opacity: ViewOpacity,
    dragged_opacity: Option<ViewOpacity>,
    dim_inactive: ViewDim,
}

/// Four logical-pixel corner radii in CSS order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CornerRadius {
    top_left: u16,
    top_right: u16,
    bottom_right: u16,
    bottom_left: u16,
}

impl CornerRadius {
    /// Creates four radii in CSS order.
    pub const fn from_corners(corners: [u16; 4]) -> Self {
        let [top_left, top_right, bottom_right, bottom_left] = corners;
        Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        }
    }

    /// Creates one uniform radius for all four corners.
    pub const fn uniform(radius: u16) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }

    /// Returns the radii in CSS order: top-left, top-right, bottom-right, bottom-left.
    pub const fn corners(self) -> [u16; 4] {
        [
            self.top_left,
            self.top_right,
            self.bottom_right,
            self.bottom_left,
        ]
    }

    /// Whether every corner is square.
    pub const fn is_zero(self) -> bool {
        self.top_left == 0 && self.top_right == 0 && self.bottom_right == 0 && self.bottom_left == 0
    }
}

impl WindowConfig {
    /// Largest accepted logical-pixel corner radius.
    pub const MAX_CORNER_RADIUS: u16 = 1024;

    /// Managed-window content radius.
    pub const fn corner_radius(self) -> CornerRadius {
        self.corner_radius
    }

    /// Whole-content opacity every managed window starts from while focused
    pub const fn opacity(self) -> ViewOpacity {
        self.opacity
    }

    /// Whole-content opacity every managed window starts from while another
    /// window holds focus
    pub const fn unfocused_opacity(self) -> ViewOpacity {
        self.unfocused_opacity
    }

    pub(crate) fn set_corner_radius(&mut self, radius: CornerRadius) {
        self.corner_radius = radius;
    }

    /// Whole-content opacity every managed window uses while a pointer move
    /// grab carries it, absent until a configuration names one
    pub const fn dragged_opacity(self) -> Option<ViewOpacity> {
        self.dragged_opacity
    }

    /// Darkening every managed window applies while another window holds
    /// focus, disabled until a configuration names one
    pub const fn dim_inactive(self) -> ViewDim {
        self.dim_inactive
    }

    pub(crate) fn set_dim_inactive(&mut self, dim: ViewDim) {
        self.dim_inactive = dim;
    }

    pub(crate) fn set_opacity(&mut self, states: crate::OpacityStates) {
        if let Some(focused) = states.focused {
            self.opacity = focused;
        }
        if let Some(unfocused) = states.unfocused {
            self.unfocused_opacity = unfocused;
        }
        if let Some(dragged) = states.dragged {
            self.dragged_opacity = Some(dragged);
        }
    }
}
