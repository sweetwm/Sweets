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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AxisAnchor {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct NaturalPixelAnchor {
    pub(crate) horizontal: AxisAnchor,
    pub(crate) vertical: AxisAnchor,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NaturalPixelPlacement {
    pub(crate) geometry: GeometryRect,
    pub(crate) clip: GeometryRect,
}

impl NaturalPixelAnchor {
    pub(crate) fn between(source: GeometryRect, destination: GeometryRect) -> Self {
        Self {
            horizontal: shared_axis_anchor(
                source.location.x,
                source.size.width,
                destination.location.x,
                destination.size.width,
            ),
            vertical: shared_axis_anchor(
                source.location.y,
                source.size.height,
                destination.location.y,
                destination.size.height,
            ),
        }
    }

    pub(crate) fn place(
        self,
        natural_size: GeometrySize,
        container: GeometryRect,
    ) -> Result<NaturalPixelPlacement, GeometryError> {
        let x = anchored_location(
            container.location.x,
            container.size.width,
            natural_size.width,
            self.horizontal,
        )?;
        let y = anchored_location(
            container.location.y,
            container.size.height,
            natural_size.height,
            self.vertical,
        )?;
        Ok(NaturalPixelPlacement {
            geometry: GeometryRect::new(GeometryPoint::new(x, y)?, natural_size),
            clip: container,
        })
    }
}

/// Selects the natural client pixels that cover an intermediate resize clip.
///
/// A pure shrink keeps the complete frozen source and crops it; a pure growth
/// uses the ready destination and reveals it. This keeps one translucent owner
/// over the backdrop instead of creating a visible old/new seam. Mixed-axis
/// changes, where neither natural frame covers the intermediate clip, retain a
/// deterministic disjoint fallback along the larger size change.
pub(crate) fn disjoint_reveal(
    clip: GeometryRect,
    progress: f64,
    source: GeometryRect,
    destination: GeometryRect,
    anchor: NaturalPixelAnchor,
) -> Result<(Option<GeometryRect>, Option<GeometryRect>), GeometryError> {
    finite([progress])?;
    let progress = progress.clamp(0.0, 1.0);
    if progress == 0.0 {
        return Ok((Some(clip), None));
    }
    if progress == 1.0 {
        return Ok((None, Some(clip)));
    }
    let source_covers_destination = source.size.width >= destination.size.width
        && source.size.height >= destination.size.height;
    let destination_covers_source = destination.size.width >= source.size.width
        && destination.size.height >= source.size.height;
    if source_covers_destination {
        return Ok((Some(clip), None));
    }
    if destination_covers_source {
        return Ok((None, Some(clip)));
    }

    let width_delta = (destination.size.width - source.size.width).abs();
    let height_delta = (destination.size.height - source.size.height).abs();
    let vertical = height_delta > width_delta;
    let (clip_location, clip_size, source_size, destination_size, axis_anchor) = if vertical {
        (
            clip.location.y,
            clip.size.height,
            source.size.height,
            destination.size.height,
            anchor.vertical,
        )
    } else {
        (
            clip.location.x,
            clip.size.width,
            source.size.width,
            destination.size.width,
            anchor.horizontal,
        )
    };
    let growing = destination_size > source_size;
    let ((source_location, source_extent), (target_location, target_extent)) =
        match (axis_anchor, growing) {
            (AxisAnchor::Start, false) => {
                let target = (destination_size * progress).clamp(0.0, clip_size);
                (
                    (clip_location + target, clip_size - target),
                    (clip_location, target),
                )
            }
            (AxisAnchor::Start, true) => {
                let source = (source_size * (1.0 - progress)).clamp(0.0, clip_size);
                (
                    (clip_location, source),
                    (clip_location + source, clip_size - source),
                )
            }
            (AxisAnchor::End, false) => {
                let target = (destination_size * progress).clamp(0.0, clip_size);
                (
                    (clip_location, clip_size - target),
                    (clip_location + clip_size - target, target),
                )
            }
            (AxisAnchor::End, true) => {
                let source = (source_size * (1.0 - progress)).clamp(0.0, clip_size);
                (
                    (clip_location + clip_size - source, source),
                    (clip_location, clip_size - source),
                )
            }
            (AxisAnchor::Center, _) => {
                let target = clip_size * progress;
                (
                    (clip_location + target, clip_size - target),
                    (clip_location, target),
                )
            }
        };

    if vertical {
        return Ok((
            Some(GeometryRect::new(
                GeometryPoint::new(clip.location.x, source_location)?,
                GeometrySize::new(clip.size.width, source_extent)?,
            )),
            Some(GeometryRect::new(
                GeometryPoint::new(clip.location.x, target_location)?,
                GeometrySize::new(clip.size.width, target_extent)?,
            )),
        ));
    }

    Ok((
        Some(GeometryRect::new(
            GeometryPoint::new(source_location, clip.location.y)?,
            GeometrySize::new(source_extent, clip.size.height)?,
        )),
        Some(GeometryRect::new(
            GeometryPoint::new(target_location, clip.location.y)?,
            GeometrySize::new(target_extent, clip.size.height)?,
        )),
    ))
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

fn shared_axis_anchor(
    source_location: f64,
    source_size: f64,
    destination_location: f64,
    destination_size: f64,
) -> AxisAnchor {
    if source_location == destination_location {
        AxisAnchor::Start
    } else if source_location + source_size == destination_location + destination_size {
        AxisAnchor::End
    } else {
        AxisAnchor::Center
    }
}

fn anchored_location(
    container_location: f64,
    container_size: f64,
    natural_size: f64,
    anchor: AxisAnchor,
) -> Result<f64, GeometryError> {
    let location = match anchor {
        AxisAnchor::Start => container_location,
        AxisAnchor::Center => container_location + (container_size - natural_size) / 2.0,
        AxisAnchor::End => container_location + container_size - natural_size,
    };
    finite([location])?;
    Ok(location)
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
        AxisAnchor, GeometryError, GeometryPoint, GeometryRect, GeometrySize, NaturalPixelAnchor,
        PixelPoint, PixelRect, PixelSize, disjoint_reveal, interpolate_rect, round_rect,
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

    #[test]
    fn natural_pixels_keep_shared_edges_or_normalized_center() {
        let source = rectangle(-100.0, 20.0, 300.0, 200.0);
        let same_left = rectangle(-100.0, 20.0, 500.0, 400.0);
        let anchor = NaturalPixelAnchor::between(source, same_left);
        assert_eq!(anchor.horizontal, AxisAnchor::Start);
        assert_eq!(anchor.vertical, AxisAnchor::Start);
        assert_eq!(
            anchor
                .place(source.size, rectangle(-100.0, 20.0, 400.0, 300.0))
                .expect("valid placement")
                .geometry,
            source
        );

        let centered = NaturalPixelAnchor::between(
            rectangle(-100.0, 20.0, 300.0, 200.0),
            rectangle(500.0, 300.0, 600.0, 500.0),
        );
        assert_eq!(centered.horizontal, AxisAnchor::Center);
        assert_eq!(centered.vertical, AxisAnchor::Center);
        assert_eq!(
            centered
                .place(
                    GeometrySize::new(300.0, 200.0).expect("valid size"),
                    rectangle(0.0, 0.0, 500.0, 400.0),
                )
                .expect("valid placement")
                .geometry,
            rectangle(100.0, 100.0, 300.0, 200.0)
        );
    }

    #[test]
    fn reveal_regions_are_disjoint_and_cover_the_intermediate_clip() {
        let clip = rectangle(-50.0, 25.0, 401.0, 299.0);
        let source_geometry = rectangle(-50.0, 25.0, 500.0, 199.0);
        let destination_geometry = rectangle(-50.0, 25.0, 300.0, 399.0);
        for anchor in [AxisAnchor::Start, AxisAnchor::Center, AxisAnchor::End] {
            let anchor = NaturalPixelAnchor {
                horizontal: anchor,
                vertical: AxisAnchor::Start,
            };
            let (source, target) =
                disjoint_reveal(clip, 0.375, source_geometry, destination_geometry, anchor)
                    .expect("valid reveal");
            let source = source.expect("source remains");
            let target = target.expect("target is visible");
            assert_eq!(source.size.width + target.size.width, clip.size.width);
            assert_eq!(source.size.height, clip.size.height);
            assert_eq!(target.size.height, clip.size.height);
            let source_right = source.location.x + source.size.width;
            let target_right = target.location.x + target.size.width;
            assert!(source_right == target.location.x || target_right == source.location.x);
        }
        let anchor = NaturalPixelAnchor::between(source_geometry, destination_geometry);
        assert_eq!(
            disjoint_reveal(clip, 0.0, source_geometry, destination_geometry, anchor,),
            Ok((Some(clip), None))
        );
        assert_eq!(
            disjoint_reveal(clip, 1.0, source_geometry, destination_geometry, anchor,),
            Ok((None, Some(clip)))
        );
    }

    #[test]
    fn vertical_tile_reflow_uses_one_covering_natural_frame() {
        let source_geometry = rectangle(500.0, 0.0, 500.0, 800.0);
        let destination_geometry = rectangle(500.0, 0.0, 500.0, 400.0);
        let clip = rectangle(500.0, 0.0, 500.0, 650.0);
        let anchor = NaturalPixelAnchor::between(source_geometry, destination_geometry);

        assert_eq!(
            disjoint_reveal(clip, 0.375, source_geometry, destination_geometry, anchor),
            Ok((Some(clip), None))
        );

        let source_geometry = destination_geometry;
        let destination_geometry = rectangle(500.0, 0.0, 500.0, 800.0);
        let clip = rectangle(500.0, 0.0, 500.0, 550.0);
        let anchor = NaturalPixelAnchor::between(source_geometry, destination_geometry);
        assert_eq!(
            disjoint_reveal(clip, 0.375, source_geometry, destination_geometry, anchor),
            Ok((None, Some(clip)))
        );
    }
}
