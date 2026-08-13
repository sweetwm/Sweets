use std::fmt;

/// Checked interpolation or integer-conversion failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GeometryError {
    NonFinite,
    NegativeSize,
    IntegerOutOfRange,
}

impl fmt::Display for GeometryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => formatter.write_str("animation geometry must remain finite"),
            Self::NegativeSize => {
                formatter.write_str("animation geometry size must not be negative")
            }
            Self::IntegerOutOfRange => {
                formatter.write_str("animation geometry exceeds the i32 coordinate range")
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GeometryPoint {
    pub(crate) x: f64,
    pub(crate) y: f64,
}

impl GeometryPoint {
    pub(crate) fn new(x: f64, y: f64) -> Result<Self, GeometryError> {
        finite([x, y])?;
        Ok(Self { x, y })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GeometrySize {
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl GeometrySize {
    pub(crate) fn new(width: f64, height: f64) -> Result<Self, GeometryError> {
        finite([width, height])?;
        if width < 0.0 || height < 0.0 {
            return Err(GeometryError::NegativeSize);
        }
        Ok(Self { width, height })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GeometryRect {
    pub(crate) location: GeometryPoint,
    pub(crate) size: GeometrySize,
}

impl GeometryRect {
    pub(crate) const fn new(location: GeometryPoint, size: GeometrySize) -> Self {
        Self { location, size }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PixelPoint {
    pub(crate) x: i32,
    pub(crate) y: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PixelSize {
    pub(crate) width: i32,
    pub(crate) height: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PixelRect {
    pub(crate) location: PixelPoint,
    pub(crate) size: PixelSize,
}

pub(crate) fn interpolate_rect(
    source: GeometryRect,
    target: GeometryRect,
    progress: f64,
) -> Result<GeometryRect, GeometryError> {
    Ok(GeometryRect::new(
        GeometryPoint::new(
            interpolate(source.location.x, target.location.x, progress)?,
            interpolate(source.location.y, target.location.y, progress)?,
        )?,
        GeometrySize::new(
            interpolate(source.size.width, target.size.width, progress)?,
            interpolate(source.size.height, target.size.height, progress)?,
        )?,
    ))
}

pub(crate) fn round_rect(rectangle: GeometryRect) -> Result<PixelRect, GeometryError> {
    Ok(PixelRect {
        location: PixelPoint {
            x: round_i32(rectangle.location.x)?,
            y: round_i32(rectangle.location.y)?,
        },
        size: PixelSize {
            width: round_i32(rectangle.size.width)?,
            height: round_i32(rectangle.size.height)?,
        },
    })
}

fn interpolate(source: f64, target: f64, progress: f64) -> Result<f64, GeometryError> {
    finite([source, target, progress])?;
    let delta = target - source;
    let value = source + delta * progress;
    finite([delta, value])?;
    Ok(value)
}

fn round_i32(value: f64) -> Result<i32, GeometryError> {
    finite([value])?;
    let rounded = value.round();
    if rounded < f64::from(i32::MIN) || rounded > f64::from(i32::MAX) {
        return Err(GeometryError::IntegerOutOfRange);
    }
    Ok(rounded as i32)
}

fn finite<const N: usize>(values: [f64; N]) -> Result<(), GeometryError> {
    values
        .iter()
        .all(|value| value.is_finite())
        .then_some(())
        .ok_or(GeometryError::NonFinite)
}

#[cfg(test)]
mod tests {
    use super::{
        GeometryError, GeometryPoint, GeometryRect, GeometrySize, PixelPoint, PixelRect, PixelSize,
        interpolate_rect, round_rect,
    };

    fn rectangle(x: f64, y: f64, width: f64, height: f64) -> GeometryRect {
        GeometryRect::new(
            GeometryPoint::new(x, y).expect("valid point"),
            GeometrySize::new(width, height).expect("valid size"),
        )
    }

    #[test]
    fn interpolates_rectangles_with_explicit_rounding() {
        let source = rectangle(-10.0, 20.0, 100.0, 80.0);
        let target = rectangle(30.0, 40.0, 140.0, 120.0);
        assert_eq!(interpolate_rect(source, target, 0.0), Ok(source));
        assert_eq!(interpolate_rect(source, target, 1.0), Ok(target));
        assert_eq!(
            round_rect(interpolate_rect(source, target, 0.5).expect("finite geometry")),
            Ok(PixelRect {
                location: PixelPoint { x: 10, y: 30 },
                size: PixelSize {
                    width: 120,
                    height: 100,
                },
            })
        );
    }

    #[test]
    fn rejects_non_finite_negative_and_overflowing_geometry() {
        assert_eq!(
            GeometryPoint::new(f64::NAN, 0.0),
            Err(GeometryError::NonFinite)
        );
        assert_eq!(
            GeometrySize::new(-1.0, 1.0),
            Err(GeometryError::NegativeSize)
        );
        assert_eq!(
            round_rect(rectangle(f64::from(i32::MAX) + 1.0, 0.0, 1.0, 1.0)),
            Err(GeometryError::IntegerOutOfRange)
        );
        assert_eq!(
            interpolate_rect(
                rectangle(0.0, 0.0, 1.0, 1.0),
                rectangle(1.0, 1.0, 2.0, 2.0),
                f64::INFINITY,
            ),
            Err(GeometryError::NonFinite)
        );
    }

    #[test]
    fn overshoot_must_not_make_size_negative() {
        assert_eq!(
            interpolate_rect(
                rectangle(0.0, 0.0, 10.0, 10.0),
                rectangle(0.0, 0.0, 20.0, 20.0),
                -2.0,
            ),
            Err(GeometryError::NegativeSize)
        );
    }
}
