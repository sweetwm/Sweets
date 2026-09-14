use smithay::utils::{Logical, Rectangle};

use crate::{desktop::OutputDescriptor, layout::LayoutRect};

/// translation between Sweets' global logical plane and X11's non-negative root plane.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::shell) struct X11CoordinateSpace {
    offset: (i32, i32),
}

impl X11CoordinateSpace {
    pub(in crate::shell) fn offset(self) -> (i32, i32) {
        self.offset
    }

    pub(in crate::shell) fn from_outputs(outputs: &[OutputDescriptor]) -> Self {
        let minimum = outputs.iter().fold((0, 0), |minimum, output| {
            let location = output.bounds().location;
            (minimum.0.min(location.0), minimum.1.min(location.1))
        });
        Self {
            offset: (minimum.0.saturating_neg(), minimum.1.saturating_neg()),
        }
    }

    pub(in crate::shell) fn to_x11(self, geometry: LayoutRect) -> LayoutRect {
        LayoutRect::new(
            (
                geometry.location.0.saturating_add(self.offset.0),
                geometry.location.1.saturating_add(self.offset.1),
            ),
            geometry.size,
        )
    }

    pub(in crate::shell) fn to_sweets(
        self,
        geometry: Rectangle<i32, Logical>,
    ) -> Rectangle<i32, Logical> {
        Rectangle::new(
            (
                geometry.loc.x.saturating_sub(self.offset.0),
                geometry.loc.y.saturating_sub(self.offset.1),
            )
                .into(),
            geometry.size,
        )
    }

    pub(in crate::shell) fn to_sweets_location(self, x: i32, y: i32) -> (i32, i32) {
        (
            x.saturating_sub(self.offset.0),
            y.saturating_sub(self.offset.1),
        )
    }
}

#[cfg(test)]
mod tests {
    use smithay::utils::Rectangle;

    use crate::{
        desktop::{OutputDescriptor, OutputIdentity},
        layout::LayoutRect,
    };

    use super::X11CoordinateSpace;

    fn output(name: &str, location: (i32, i32), size: (i32, i32)) -> OutputDescriptor {
        OutputDescriptor::new(
            OutputIdentity::new(name, "test", "test", name),
            name.to_owned(),
            LayoutRect::new(location, size),
        )
    }

    #[test]
    fn x11_plane_normalizes_only_negative_global_origins() {
        let coordinates = X11CoordinateSpace::from_outputs(&[
            output("left", (-800, 0), (800, 600)),
            output("top", (0, -600), (800, 600)),
            output("center", (0, 0), (800, 600)),
        ]);
        let sweets = LayoutRect::new((-800, 25), (640, 480));
        let x11 = coordinates.to_x11(sweets);
        assert_eq!(x11, LayoutRect::new((0, 625), (640, 480)));
        assert_eq!(
            coordinates.to_sweets(Rectangle::new(x11.location.into(), x11.size.into())),
            Rectangle::new(sweets.location.into(), sweets.size.into())
        );

        let unchanged = X11CoordinateSpace::from_outputs(&[output("one", (100, 50), (800, 600))]);
        assert_eq!(unchanged.to_x11(sweets), sweets);
    }
}
