use std::hash::{Hash, Hasher};

use smithay::{
    backend::allocator::Fourcc,
    output::{Output, WeakOutput},
    reexports::wayland_server::protocol::wl_shm,
    utils::{Logical, Physical, Point, Rectangle, Size, Transform},
};

use crate::desktop::ViewId;

use super::{CAPTURE_BYTES_PER_PIXEL, CaptureError, MAX_CAPTURE_AREA};

type RegionGeometry = (Size<i32, Physical>, Point<i32, Physical>);

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum CaptureSource {
    Output {
        output: WeakOutput,
        mode_size: (i32, i32),
    },
    View(ViewId),
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum CaptureFormat {
    Xrgb8888,
    Argb8888,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CaptureTarget {
    pub(crate) source: CaptureSource,
    pub(crate) output_name: String,
    pub(crate) buffer_size: Size<i32, Physical>,
    pub(crate) region_location: Point<i32, Physical>,
    pub(crate) scale_units: u32,
    pub(crate) transform: Transform,
    pub(crate) include_cursor: bool,
    pub(crate) format: CaptureFormat,
    view_logical_size: Option<Size<i32, Logical>>,
}

impl Hash for CaptureTarget {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.source.hash(state);
        self.output_name.hash(state);
        (self.buffer_size.w, self.buffer_size.h).hash(state);
        (self.region_location.x, self.region_location.y).hash(state);
        self.scale_units.hash(state);
        self.transform.hash(state);
        self.include_cursor.hash(state);
        self.format.hash(state);
        self.view_logical_size
            .map(|size| (size.w, size.h))
            .hash(state);
    }
}

impl CaptureTarget {
    pub(crate) fn full(output: &Output, include_cursor: bool) -> Result<Self, CaptureError> {
        let mode = output.current_mode().ok_or(CaptureError::MissingMode)?;
        Self::validated(
            output,
            mode.size,
            mode.size,
            Point::from((0, 0)),
            include_cursor,
        )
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
        Self::validated(
            output,
            mode.size,
            buffer_size,
            region_location,
            include_cursor,
        )
    }

    pub(crate) fn view(
        output: &Output,
        view_id: ViewId,
        logical_size: Size<i32, Logical>,
    ) -> Result<Self, CaptureError> {
        if logical_size.w <= 0 || logical_size.h <= 0 {
            return Err(CaptureError::InvalidRegion);
        }
        let scale = output.current_scale().fractional_scale();
        if !scale.is_finite() || scale <= 0.0 {
            return Err(CaptureError::InvalidScale);
        }
        let buffer_size = logical_size.to_physical_precise_round(scale);
        capture_byte_len(buffer_size)?;
        let scale_units = scale_units(scale)?;
        Ok(Self {
            source: CaptureSource::View(view_id),
            output_name: output.name(),
            buffer_size,
            region_location: Point::from((0, 0)),
            scale_units,
            transform: Transform::Normal,
            include_cursor: false,
            format: CaptureFormat::Argb8888,
            view_logical_size: Some(logical_size),
        })
    }

    fn validated(
        output: &Output,
        mode_size: Size<i32, Physical>,
        buffer_size: Size<i32, Physical>,
        region_location: Point<i32, Physical>,
        include_cursor: bool,
    ) -> Result<Self, CaptureError> {
        capture_byte_len(buffer_size)?;
        let scale = output.current_scale().fractional_scale();
        let scale_units = scale_units(scale)?;
        Ok(Self {
            source: CaptureSource::Output {
                output: output.downgrade(),
                mode_size: (mode_size.w, mode_size.h),
            },
            output_name: output.name(),
            buffer_size,
            region_location,
            scale_units,
            transform: output.current_transform(),
            include_cursor,
            format: CaptureFormat::Xrgb8888,
            view_logical_size: None,
        })
    }

    pub(crate) fn matches_output(&self, output: &Output) -> bool {
        let CaptureSource::Output {
            output: negotiated_output,
            mode_size,
        } = &self.source
        else {
            return false;
        };
        negotiated_output == output
            && output.current_transform() == self.transform
            && scale_units(output.current_scale().fractional_scale()) == Ok(self.scale_units)
            && output
                .current_mode()
                .is_some_and(|mode| (mode.size.w, mode.size.h) == *mode_size)
    }

    pub(crate) fn byte_len(&self) -> u64 {
        capture_byte_len(self.buffer_size).unwrap_or(0)
    }

    pub(crate) fn scale(&self) -> f64 {
        f64::from(self.scale_units) / 120.0
    }

    pub(crate) fn view_id(&self) -> Option<ViewId> {
        match self.source {
            CaptureSource::Output { .. } => None,
            CaptureSource::View(view_id) => Some(view_id),
        }
    }

    pub(crate) fn view_logical_size(&self) -> Option<Size<i32, Logical>> {
        self.view_logical_size
    }

    pub(crate) fn fourcc(&self) -> Fourcc {
        match self.format {
            CaptureFormat::Xrgb8888 => Fourcc::Xrgb8888,
            CaptureFormat::Argb8888 => Fourcc::Argb8888,
        }
    }

    pub(crate) fn shm_format(&self) -> wl_shm::Format {
        match self.format {
            CaptureFormat::Xrgb8888 => wl_shm::Format::Xrgb8888,
            CaptureFormat::Argb8888 => wl_shm::Format::Argb8888,
        }
    }

    pub(crate) fn clear_color(&self, output_clear_color: [f32; 4]) -> [f32; 4] {
        match self.source {
            CaptureSource::Output { .. } => output_clear_color,
            CaptureSource::View(_) => [0.0, 0.0, 0.0, 0.0],
        }
    }
}

fn scale_units(scale: f64) -> Result<u32, CaptureError> {
    if !scale.is_finite() || scale <= 0.0 {
        return Err(CaptureError::InvalidScale);
    }
    let units = (scale * 120.0).round();
    u32::try_from(units as i64).map_err(|_| CaptureError::InvalidScale)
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
    use smithay::{
        output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
        utils::{Logical, Physical, Rectangle, Size, Transform},
    };

    use super::{
        CaptureError, CaptureTarget, capture_byte_len, capture_region_geometry, scale_units,
    };

    #[test]
    fn a_queued_region_requires_the_same_output_and_pixel_geometry() {
        let output = Output::new(
            "capture".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "test".into(),
                model: "test".into(),
                serial_number: String::new(),
            },
        );
        let mode = Mode {
            size: (400, 240).into(),
            refresh: 60_000,
        };
        output.change_current_state(Some(mode), None, None, None);
        let region = Rectangle::new((20, 25).into(), (100, 60).into());
        let target = CaptureTarget::region(&output, region, false).expect("valid capture region");
        assert!(target.matches_output(&output));

        let replacement = Output::new(output.name(), output.physical_properties());
        replacement.change_current_state(Some(mode), None, None, None);
        assert!(!target.matches_output(&replacement));

        let smaller = Mode {
            size: (320, 240).into(),
            ..mode
        };
        output.change_current_state(Some(smaller), None, None, None);
        assert!(!target.matches_output(&output));
        output.change_current_state(Some(mode), None, Some(Scale::Fractional(1.5)), None);
        assert!(!target.matches_output(&output));
        output.change_current_state(None, Some(Transform::_90), Some(Scale::Integer(1)), None);
        assert!(!target.matches_output(&output));
    }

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

    #[test]
    fn view_capture_scale_and_alpha_geometry_are_bounded() {
        assert_eq!(scale_units(1.5), Ok(180));
        assert_eq!(scale_units(0.0), Err(CaptureError::InvalidScale));
        assert_eq!(
            capture_byte_len(Size::<i32, Physical>::from((2880, 1620))),
            Ok(18_662_400)
        );
    }
}
