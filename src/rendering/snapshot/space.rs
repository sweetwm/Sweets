//! Which output space a cached view image is expressed in.
//!
//! Cached render elements carry output-local physical coordinates at one
//! output's scale, because that is what the frame they were taken from was
//! drawn in. One renderer's image store serves every output that renderer
//! drives, so an output asking for an image taken on another one has to convert
//! it into its own space first.

use smithay::utils::{Logical, Physical, Point, Rectangle};

use crate::rendering::{SceneOutput, geometry::physical_rect_from_precise_rounded_edges};

/// The output space one cached image is expressed in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SnapshotOutputSpace {
    name: String,
    geometry: Rectangle<i32, Logical>,
    scale: f64,
}

impl SnapshotOutputSpace {
    pub(super) fn new(name: &str, geometry: Rectangle<i32, Logical>, scale: f64) -> Self {
        Self {
            name: name.to_owned(),
            geometry,
            scale,
        }
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) const fn geometry(&self) -> Rectangle<i32, Logical> {
        self.geometry
    }

    pub(super) const fn scale(&self) -> f64 {
        self.scale
    }

    /// True when `output_name` is the output this image was taken on, which is
    /// the one whose frame may retire or re-ring it.
    pub(super) fn owns(&self, output_name: &str) -> bool {
        self.name == output_name
    }

    /// Where an output-local physical point of this space lies on the desktop.
    fn to_global(&self, point: Point<f64, Physical>) -> Point<f64, Logical> {
        point.to_logical(self.scale) + self.geometry.loc.to_f64()
    }

    fn global_to_local(&self, point: Point<f64, Logical>) -> Point<f64, Physical> {
        (point - self.geometry.loc.to_f64()).to_physical(self.scale)
    }

    /// The logical offset an output-local logical rectangle moves by.
    fn logical_offset_to(&self, target: &Self) -> Point<f64, Logical> {
        (self.geometry.loc - target.geometry.loc).to_f64()
    }

    pub(super) fn relocate_point(
        &self,
        target: &Self,
        point: Point<f64, Physical>,
    ) -> Point<f64, Physical> {
        target.global_to_local(self.to_global(point))
    }

    /// Both endpoints are converted and the size derived from them, so a
    /// relocated rectangle keeps the shared-edge discipline the rest of the
    /// renderer uses rather than rounding location and size apart.
    pub(super) fn relocate_rect(
        &self,
        target: &Self,
        rect: Rectangle<i32, Physical>,
    ) -> Rectangle<i32, Physical> {
        let origin = self.to_global(rect.loc.to_f64()) - target.geometry.loc.to_f64();
        physical_rect_from_precise_rounded_edges(
            Rectangle::new(origin, rect.size.to_f64().to_logical(self.scale)),
            target.scale,
        )
    }

    pub(super) fn relocate_logical(
        &self,
        target: &Self,
        rect: Rectangle<f64, Logical>,
    ) -> Rectangle<f64, Logical> {
        Rectangle::new(rect.loc + self.logical_offset_to(target), rect.size)
    }
}

impl From<SceneOutput<'_>> for SnapshotOutputSpace {
    fn from(output: SceneOutput<'_>) -> Self {
        Self::new(output.name, output.geometry, output.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::SnapshotOutputSpace;
    use smithay::utils::{Point, Rectangle};

    /// A cached image is expressed in the space of the output that drew it, and
    /// a window crossing a monitor seam is asked for on the other one too. The
    /// two monitors here are the shape that hid several cross-output defects on
    /// real hardware: the same logical size at different densities.
    #[test]
    fn one_image_lands_on_the_same_desktop_pixels_from_either_output() {
        let left = SnapshotOutputSpace::new(
            "HL-1",
            Rectangle::new((0, 0).into(), (2560, 1440).into()),
            1.0,
        );
        let right = SnapshotOutputSpace::new(
            "HL-2",
            Rectangle::new((2560, 0).into(), (2560, 1440).into()),
            1.5,
        );

        // A window at desktop 100,200 is 100,200 physical on the left monitor
        // and 150,300 physical past the seam on the right one.
        let on_left = Point::<f64, _>::from((100.0, 200.0));
        assert_eq!(
            left.relocate_point(&right, on_left),
            Point::from((-3690.0, 300.0))
        );
        assert_eq!(
            right.relocate_point(&left, Point::from((-3690.0, 300.0))),
            on_left
        );

        // A rectangle converts both endpoints and derives its size from them,
        // so its far edge stays on the same desktop pixel rather than drifting
        // by the rounding of an independently scaled size.
        assert_eq!(
            left.relocate_rect(&right, Rectangle::new((100, 200).into(), (300, 400).into())),
            Rectangle::new((-3690, 300).into(), (450, 600).into())
        );

        // An output-local logical shape only moves by the offset between the
        // two origins; its size is already density-independent.
        assert_eq!(
            left.relocate_logical(
                &right,
                Rectangle::new((100.0, 200.0).into(), (300.0, 400.0).into())
            ),
            Rectangle::new((-2460.0, 200.0).into(), (300.0, 400.0).into())
        );

        // Its own space is not a relocation, which is what keeps every
        // single-output frame byte-identical to before.
        assert_eq!(
            left,
            SnapshotOutputSpace::new("HL-1", left.geometry, left.scale)
        );
    }
}
