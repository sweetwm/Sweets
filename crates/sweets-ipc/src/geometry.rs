use serde::{Deserialize, Serialize};

use crate::{RuleAnchor, WindowId};

/// partial content size and placement for one visible floating window
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowFloatingGeometry {
    /// exact mapped window ID from the window queries
    pub window: WindowId,
    /// content width: a work-area fraction up to 1, otherwise logical pixels
    #[serde(default)]
    pub width: Option<f64>,
    /// content height in the same units as width
    #[serde(default)]
    pub height: Option<f64>,
    /// placement in the target window's work area, after size constraints
    #[serde(default)]
    pub position: Option<FloatingPosition>,
}

/// work-area anchor with optional nonnegative inward offsets
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FloatingPosition {
    /// named work-area anchor
    pub anchor: RuleAnchor,
    /// horizontal offset in preset units; zero keeps the anchor
    #[serde(default)]
    pub x: f64,
    /// vertical offset in preset units; zero keeps the anchor
    #[serde(default)]
    pub y: f64,
}
