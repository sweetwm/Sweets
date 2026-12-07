use std::fmt;

/// checked finite interpolation failure
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GeometryError {
    NonFiniteProgress,
    NegativeSize,
}

impl fmt::Display for GeometryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteProgress => {
                formatter.write_str("animation geometry progress must be finite")
            }
            Self::NegativeSize => formatter.write_str("animation size must not be negative"),
        }
    }
}

/// interpolates two i32 coordinates with property-safe clamped progress
pub(crate) fn interpolate_i32(
    source: i32,
    target: i32,
    progress: f64,
) -> Result<i32, GeometryError> {
    if !progress.is_finite() {
        return Err(GeometryError::NonFiniteProgress);
    }
    interpolate_position_i32(source, target, progress.clamp(0.0, 1.0))
}

/// interpolates position without discarding curve overshoot
pub(crate) fn interpolate_position_i32(
    source: i32,
    target: i32,
    progress: f64,
) -> Result<i32, GeometryError> {
    if !progress.is_finite() {
        return Err(GeometryError::NonFiniteProgress);
    }
    let source = f64::from(source);
    let value = source + (f64::from(target) - source) * progress;
    // Rust's float-to-integer cast saturates at i32 bounds, including when
    // finite progress overflows the multiplication. Travel is never wrapped
    Ok(value.round() as i32)
}

#[cfg(test)]
mod tests {
    use super::{GeometryError, interpolate_i32, interpolate_position_i32};

    #[test]
    fn overshoot_is_clamped_before_integer_geometry_conversion() {
        assert_eq!(interpolate_i32(i32::MIN, i32::MAX, -4.0), Ok(i32::MIN));
        assert_eq!(interpolate_i32(i32::MIN, i32::MAX, 4.0), Ok(i32::MAX));
        assert_eq!(interpolate_i32(-10, 30, 0.5), Ok(10));
        assert_eq!(
            interpolate_i32(0, 1, f64::NAN),
            Err(GeometryError::NonFiniteProgress)
        );
        assert_eq!(interpolate_position_i32(0, 100, 1.1), Ok(110));
        assert_eq!(interpolate_position_i32(0, 100, -0.1), Ok(-10));
        assert_eq!(
            interpolate_position_i32(i32::MIN, i32::MAX, 4.0),
            Ok(i32::MAX)
        );
        assert_eq!(
            interpolate_position_i32(i32::MIN, i32::MAX, -4.0),
            Ok(i32::MIN)
        );
        assert_eq!(
            interpolate_position_i32(0, 1, f64::INFINITY),
            Err(GeometryError::NonFiniteProgress)
        );
    }
}
