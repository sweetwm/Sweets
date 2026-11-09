pub(crate) mod artwork;
pub(crate) mod lua;

use std::sync::Arc;

use crate::Rgba;

/// a static desktop paint, with optional soft blobs composited in list order
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Background {
    base: BackgroundBase,
    blobs: Arc<[BackgroundBlob]>,
}

/// the paint underneath a background's optional blobs
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BackgroundBase {
    Solid(Rgba),
    /// colors in top-left, top-right, bottom-left, bottom-right order
    Gradient([Rgba; 4]),
    Radial(BackgroundRadial),
}

/// a circular gradient positioned in output coordinates
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackgroundRadial {
    center: Rgba,
    edge: Rgba,
    x: u8,
    y: u8,
    radius: u16,
}

/// soft circular overlay composited above the base paint
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackgroundBlob {
    color: Rgba,
    opacity: u8,
    x: u8,
    y: u8,
    radius: u16,
}

impl Default for Background {
    fn default() -> Self {
        Self::solid(Rgba::new(6, 8, 10, 255))
    }
}

impl Background {
    pub const MAX_BLOBS: usize = 8;

    pub fn solid(color: Rgba) -> Self {
        Self {
            base: BackgroundBase::Solid(color),
            blobs: Arc::from([]),
        }
    }

    pub fn base(&self) -> &BackgroundBase {
        &self.base
    }

    pub fn blobs(&self) -> &[BackgroundBlob] {
        &self.blobs
    }

    pub fn is_solid(&self) -> bool {
        matches!(self.base, BackgroundBase::Solid(_)) && self.blobs.is_empty()
    }

    /// solid paint, or an opaque fallback if the generated paint cannot render
    pub fn clear_color(&self) -> Rgba {
        match &self.base {
            BackgroundBase::Solid(color) => *color,
            BackgroundBase::Gradient(colors) => colors[0],
            BackgroundBase::Radial(radial) => radial.edge,
        }
    }
}

impl BackgroundRadial {
    pub fn center(&self) -> Rgba {
        self.center
    }

    pub fn edge(&self) -> Rgba {
        self.edge
    }

    /// centre as percentages from the output's left and top edges
    pub fn position(&self) -> (u8, u8) {
        (self.x, self.y)
    }

    /// radius as a percentage of half the output's shorter edge
    pub fn radius(&self) -> u16 {
        self.radius
    }
}

impl BackgroundBlob {
    pub fn color(&self) -> Rgba {
        self.color
    }

    /// opacity percent, multiplied by colour alpha
    pub fn opacity(&self) -> u8 {
        self.opacity
    }

    /// centre as percentages from the output's left and top edges
    pub fn position(&self) -> (u8, u8) {
        (self.x, self.y)
    }

    /// radius as a percentage of half the output's shorter edge
    pub fn radius(&self) -> u16 {
        self.radius
    }
}
