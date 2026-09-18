pub(crate) mod lua;

use crate::{CornerRadius, Edges};

/// partial border appearance one override level supplies
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BorderStyleOverride {
    width: Option<u16>,
}

impl BorderStyleOverride {
    /// border width at this level or None to inherit
    pub fn width(self) -> Option<u16> {
        self.width
    }

    pub(crate) fn set_width(&mut self, width: u16) {
        self.width = Some(width);
    }
}

/// partial gap appearance one override level supplies
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GapsStyleOverride {
    inner: Option<u16>,
    outer: Option<Edges>,
    smart: Option<bool>,
}

impl GapsStyleOverride {
    /// inner gap at this level or None to inherit
    pub fn inner(self) -> Option<u16> {
        self.inner
    }

    /// per-edge outer gap at this level or None to inherit
    pub fn outer(self) -> Option<Edges> {
        self.outer
    }

    /// smart-gap policy at this level or None to inherit
    pub fn smart(self) -> Option<bool> {
        self.smart
    }

    pub(crate) fn set_inner(&mut self, inner: u16) {
        self.inner = Some(inner);
    }

    pub(crate) fn set_outer(&mut self, outer: Edges) {
        self.outer = Some(outer);
    }

    pub(crate) fn set_smart(&mut self, smart: bool) {
        self.smart = Some(smart);
    }
}

/// partial managed window appearance one override level supplies
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WindowStyleOverride {
    corner_radius: Option<CornerRadius>,
}

impl WindowStyleOverride {
    /// corner radius at this level or None to inherit
    pub fn corner_radius(self) -> Option<CornerRadius> {
        self.corner_radius
    }

    pub(crate) fn set_corner_radius(&mut self, radius: CornerRadius) {
        self.corner_radius = Some(radius);
    }
}

/// the appearance one level of the override chain supplies
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StyleOverride {
    border: BorderStyleOverride,
    gaps: GapsStyleOverride,
    window: WindowStyleOverride,
}

impl StyleOverride {
    /// border overrides at this level
    pub fn border(self) -> BorderStyleOverride {
        self.border
    }

    /// gap overrides at this level
    pub fn gaps(self) -> GapsStyleOverride {
        self.gaps
    }

    /// managed-window overrides at this level
    pub fn window(self) -> WindowStyleOverride {
        self.window
    }

    /// whether this level overrides nothing
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }

    pub(crate) fn border_mut(&mut self) -> &mut BorderStyleOverride {
        &mut self.border
    }

    pub(crate) fn gaps_mut(&mut self) -> &mut GapsStyleOverride {
        &mut self.gaps
    }

    pub(crate) fn window_mut(&mut self) -> &mut WindowStyleOverride {
        &mut self.window
    }
}
