use std::hash::{Hash, Hasher};

use smithay::{
    output::Output,
    utils::{Logical, Physical, Point, Rectangle, Size, Transform},
};

use super::{CAPTURE_BYTES_PER_PIXEL, CaptureError, MAX_CAPTURE_AREA};

type RegionGeometry = (Size<i32, Physical>, Point<i32, Physical>);

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CaptureTarget {
    pub(crate) output_name: String,
    pub(crate) buffer_size: Size<i32, Physical>,
    pub(crate) region_location: Point<i32, Physical>,
    pub(crate) scale_units: u32,
    pub(crate) transform: Transform,
    pub(crate) include_cursor: bool,
}

impl Hash for CaptureTarget {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.output_name.hash(state);
        (self.buffer_size.w, self.buffer_size.h).hash(state);
        (self.region_location.x, self.region_location.y).hash(state);
        self.scale_units.hash(state);
        self.transform.hash(state);
        self.include_cursor.hash(state);
    }
}

impl CaptureTarget {
    pub(crate) fn full(output: &Output, include_cursor: bool) -> Result<Self, CaptureError> {
        let mode = output.current_mode().ok_or(CaptureError::MissingMode)?;
        Self::validated(output, mode.size, Point::from((0, 0)), include_cursor)
    }

    pub(crate) fn region(
        output: &Output,
        requested: Rectangle<i32, Logical>,
        include_cursor: bool,
    ) -> Result<Self, CaptureError> {
        let mode = output.current_mode().ok_or(CaptureError::MissingMode)?;
        let transform = output.current_transform();
        let (buffer_size, region_location) = capture_region_geometry(
            mode.size,
            output.current_scale().fractional_scale(),
            transform,
            requested,
        )?;
        Self::validated(output, buffer_size, region_location, include_cursor)
    }

    fn validated(
        output: &Output,
        buffer_size: Size<i32, Physical>,
        region_location: Point<i32, Physical>,
        include_cursor: bool,
    ) -> Result<Self, CaptureError> {
        capture_byte_len(buffer_size)?;
        let scale = output.current_scale().fractional_scale();
        let scale_units = (scale * 120.0).round();
        let scale_units =
            u32::try_from(scale_units as i64).map_err(|_| CaptureError::InvalidScale)?;
        Ok(Self {
            output_name: output.name(),
            buffer_size,
            region_location,
            scale_units,
            transform: output.current_transform(),
            include_cursor,
        })
    }

    pub(crate) fn byte_len(&self) -> u64 {
        capture_byte_len(self.buffer_size).unwrap_or(0)
    }

    pub(crate) fn scale(&self) -> f64 {
        f64::from(self.scale_units) / 120.0
    }
}

pub(super) fn capture_byte_len(size: Size<i32, Physical>) -> Result<u64, CaptureError> {
    if size.w <= 0 || size.h <= 0 {
        return Err(CaptureError::InvalidRegion);
    }
    let area = u64::try_from(size.w)
        .ok()
        .and_then(|width| {
            u64::try_from(size.h)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .ok_or(CaptureError::BufferTooLarge)?;
    if area > MAX_CAPTURE_AREA {
        return Err(CaptureError::BufferTooLarge);
    }
    area.checked_mul(u64::from(CAPTURE_BYTES_PER_PIXEL))
        .ok_or(CaptureError::BufferTooLarge)
}

fn capture_region_geometry(
    mode_size: Size<i32, Physical>,
    scale: f64,
    transform: Transform,
    requested: Rectangle<i32, Logical>,
) -> Result<RegionGeometry, CaptureError> {
    if requested.loc.x < 0
        || requested.loc.y < 0
        || requested.size.w <= 0
        || requested.size.h <= 0
        || !scale.is_finite()
        || scale <= 0.0
    {
        return Err(CaptureError::InvalidRegion);
    }
    let transformed_size = transform.transform_size(mode_size);
    let requested = requested.to_physical_precise_round(scale);
    let captured = requested
        .intersection(Rectangle::from_size(transformed_size))
        .ok_or(CaptureError::InvalidRegion)?;
    let untransformed = transform
        .invert()
        .transform_rect_in(captured, &transformed_size);
    capture_byte_len(untransformed.size)?;
    Ok((untransformed.size, captured.loc))
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Physical, Rectangle, Size, Transform};

    use super::{CaptureError, capture_region_geometry};

    #[test]
    fn capture_regions_convert_fractional_scale_and_every_transform() {
        let mode: Size<i32, Physical> = (3840, 2160).into();
        let requested = Rectangle::<i32, Logical>::new((10, 20).into(), (100, 200).into());
        for transform in [
            Transform::Normal,
            Transform::_90,
            Transform::_180,
            Transform::_270,
            Transform::Flipped,
            Transform::Flipped90,
            Transform::Flipped180,
            Transform::Flipped270,
        ] {
            let result = capture_region_geometry(mode, 1.5, transform, requested);
            assert!(result.is_ok(), "valid region failed for {transform:?}");
            let Ok((size, location)) = result else {
                continue;
            };
            let expected_size = if matches!(
                transform,
                Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
            ) {
                (300, 150).into()
            } else {
                (150, 300).into()
            };
            assert_eq!(size, expected_size, "{transform:?}");
            assert_eq!(location, (15, 30).into(), "{transform:?}");
        }

        assert_eq!(
            capture_region_geometry(
                (100, 80).into(),
                1.0,
                Transform::Normal,
                Rectangle::new((90, 70).into(), (20, 20).into()),
            ),
            Ok(((10, 10).into(), (90, 70).into()))
        );
        assert_eq!(
            capture_region_geometry(
                mode,
                1.0,
                Transform::Normal,
                Rectangle::new((-1, 0).into(), (10, 10).into()),
            ),
            Err(CaptureError::InvalidRegion)
        );
    }
}
