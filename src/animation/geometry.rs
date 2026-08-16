use std::fmt;

/// Checked finite interpolation failure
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

/// Interpolates two i32 coordinates with property-safe clamped progress
pub(crate) fn interpolate_i32(
    source: i32,
    target: i32,
    progress: f64,
) -> Result<i32, GeometryError> {
    if !progress.is_finite() {
        return Err(GeometryError::NonFiniteProgress);
    }
    let progress = progress.clamp(0.0, 1.0);
    let source = f64::from(source);
    let value = source + (f64::from(target) - source) * progress;
    // Clamped interpolation of two i32 endpoints is always inside i32 range.
    Ok(value.round() as i32)
}

/// Size interpolation rejects invalid endpoints and cannot become negative
pub(crate) fn interpolate_nonnegative_i32(
    source: i32,
    target: i32,
    progress: f64,
) -> Result<i32, GeometryError> {
    if source < 0 || target < 0 {
        return Err(GeometryError::NegativeSize);
    }
    interpolate_i32(source, target, progress)
}

#[cfg(test)]
mod tests {
    use super::{GeometryError, interpolate_i32, interpolate_nonnegative_i32};

    #[test]
    fn overshoot_is_clamped_before_integer_geometry_conversion() {
        assert_eq!(interpolate_i32(i32::MIN, i32::MAX, -4.0), Ok(i32::MIN));
        assert_eq!(interpolate_i32(i32::MIN, i32::MAX, 4.0), Ok(i32::MAX));
        assert_eq!(interpolate_i32(-10, 30, 0.5), Ok(10));
        assert_eq!(
            interpolate_i32(0, 1, f64::NAN),
            Err(GeometryError::NonFiniteProgress)
        );
        assert_eq!(
            interpolate_nonnegative_i32(-1, 10, 0.5),
            Err(GeometryError::NegativeSize)
        );
        assert_eq!(interpolate_nonnegative_i32(10, 20, -2.0), Ok(10));
    }
}
