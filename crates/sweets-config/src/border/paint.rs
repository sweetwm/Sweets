use crate::Rgba;

/// color space used to interpolate a paint's stops
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GradientSpace {
    #[default]
    Srgb,
    Linear,
    Oklab,
}

impl GradientSpace {
    pub(crate) const ALL: [Self; 3] = [Self::Srgb, Self::Linear, Self::Oklab];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Srgb => "srgb",
            Self::Linear => "linear",
            Self::Oklab => "oklab",
        }
    }
}

/// frame over which the gradient's stops are distributed
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GradientSpan {
    #[default]
    Window,
    Monitor,
}

impl GradientSpan {
    pub(crate) const ALL: [Self; 2] = [Self::Window, Self::Monitor];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Monitor => "monitor",
        }
    }
}

/// one color or a gradient with evenly spaced stops
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BorderPaint {
    stops: [Rgba; Self::MAX_STOPS],
    count: u8,
    angle: u16,
    space: GradientSpace,
    span: GradientSpan,
}

impl BorderPaint {
    /// largest accepted number of gradient stops
    pub const MAX_STOPS: usize = 8;

    /// largest accepted angle, one degree short of a full turn
    pub const MAX_ANGLE: u16 = 359;

    /// the colour drawn across the whole ring
    pub(crate) const fn solid(color: Rgba) -> Self {
        Self {
            stops: [color; Self::MAX_STOPS],
            count: 1,
            angle: 0,
            space: GradientSpace::Srgb,
            span: GradientSpan::Window,
        }
    }

    /// a gradient over `stops`, travelling `angle` degrees clockwise from left
    /// to right
    pub(crate) fn gradient(
        stops: &[Rgba],
        angle: u16,
        space: GradientSpace,
        span: GradientSpan,
    ) -> Option<Self> {
        if stops.is_empty() || stops.len() > Self::MAX_STOPS || angle > Self::MAX_ANGLE {
            return None;
        }
        if let [color] = stops {
            return Some(Self::solid(*color));
        }
        let last = *stops.last()?;
        let mut paint = Self {
            stops: [last; Self::MAX_STOPS],
            count: stops.len() as u8,
            angle,
            space,
            span,
        };
        paint.stops[..stops.len()].copy_from_slice(stops);
        Some(paint)
    }

    /// the gradient stops, in order, always at least one
    pub fn stops(&self) -> &[Rgba] {
        &self.stops[..usize::from(self.count).clamp(1, Self::MAX_STOPS)]
    }

    /// degrees clockwise from left-to-right. Meaningless for a solid colour
    pub fn angle(self) -> u16 {
        self.angle
    }

    pub fn space(self) -> GradientSpace {
        self.space
    }

    pub fn span(self) -> GradientSpan {
        self.span
    }

    /// whether this paint is one colour rather than a gradient
    pub fn is_solid(self) -> bool {
        self.count <= 1
    }
}

impl Default for BorderPaint {
    fn default() -> Self {
        Self::solid(Rgba::new(0, 0, 0, 0xff))
    }
}

#[cfg(test)]
mod tests {
    use super::{BorderPaint, GradientSpace, GradientSpan};
    use crate::Rgba;

    const RED: Rgba = Rgba::new(0xff, 0, 0, 0xff);
    const BLUE: Rgba = Rgba::new(0, 0, 0xff, 0xff);

    #[test]
    fn a_solid_paint_is_one_stop() {
        let paint = BorderPaint::solid(RED);
        assert!(paint.is_solid());
        assert_eq!(paint.stops(), &[RED]);
    }

    #[test]
    fn a_gradient_keeps_its_stops_angle_and_space() {
        let paint = BorderPaint::gradient(
            &[RED, BLUE],
            45,
            GradientSpace::Oklab,
            GradientSpan::Monitor,
        )
        .expect("two stops are accepted");
        assert!(!paint.is_solid());
        assert_eq!(paint.stops(), &[RED, BLUE]);
        assert_eq!(paint.angle(), 45);
        assert_eq!(paint.space(), GradientSpace::Oklab);
        assert_eq!(paint.span(), GradientSpan::Monitor);
    }

    #[test]
    fn out_of_range_stop_counts_and_angles_are_rejected() {
        let space = GradientSpace::default();
        let span = GradientSpan::default();
        assert!(BorderPaint::gradient(&[], 0, space, span).is_none());
        assert!(
            BorderPaint::gradient(&[RED; BorderPaint::MAX_STOPS + 1], 0, space, span).is_none()
        );
        assert!(BorderPaint::gradient(&[RED, BLUE], 360, space, span).is_none());
    }
}
