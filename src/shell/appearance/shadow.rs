//! Where one view's drop shadow is drawn, and how far it reaches

use sweets_config::{CornerRadius, ShadowConfig};

use crate::layout::LayoutRect;

/// Where one view's shadow is drawn, resolved from the rectangles it belongs to
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ShadowGeometry {
    pub(crate) shape: LayoutRect,
    pub(crate) radius: CornerRadius,
    pub(crate) hole: LayoutRect,
    pub(crate) hole_radius: CornerRadius,
    pub(crate) reach: i32,
}

impl ShadowGeometry {
    /// The rectangle this shadow can put a pixel in
    pub(crate) fn support(self) -> LayoutRect {
        inflate(self.shape, self.reach)
    }
}

/// Whether this policy draws a shadow for a view in one live state
pub(crate) fn draws(config: ShadowConfig, rule: Option<bool>, floating: bool) -> bool {
    if config.draws_nothing() {
        return false;
    }
    match rule {
        Some(enabled) => enabled,
        None => floating || !config.floating_only(),
    }
}

/// Where the shadow for `outer` is drawn
pub(crate) fn geometry(
    outer: LayoutRect,
    content: LayoutRect,
    radius: CornerRadius,
    config: ShadowConfig,
) -> ShadowGeometry {
    let scale = f64::from(config.scale().value());
    let centre = (
        outer.location.0.saturating_add(outer.size.0 / 2),
        outer.location.1.saturating_add(outer.size.1 / 2),
    );
    let about = |value: i32, centre: i32| {
        centre.saturating_add((f64::from(value.saturating_sub(centre)) * scale).round() as i32)
    };
    let extent = |value: i32| ((f64::from(value) * scale).round() as i32).max(0);
    let shape = LayoutRect::new(
        (
            about(outer.location.0, centre.0).saturating_add(config.offset().x()),
            about(outer.location.1, centre.1).saturating_add(config.offset().y()),
        ),
        (extent(outer.size.0), extent(outer.size.1)),
    );
    let border = content.location.0.saturating_sub(outer.location.0).max(0);
    let hole_radius = CornerRadius::from_corners(radius.corners().map(|corner| {
        if corner == 0 {
            0
        } else {
            corner.saturating_add(border.clamp(0, i32::from(u16::MAX)) as u16)
        }
    }));
    ShadowGeometry {
        shape,
        radius: scaled_radius(hole_radius, scale),
        hole: outer,
        hole_radius,
        reach: if config.sharp() {
            0
        } else {
            i32::from(config.range().value())
        },
    }
}

/// The rectangle two others together occupy
pub(crate) fn union(first: LayoutRect, second: LayoutRect) -> LayoutRect {
    let right = first
        .location
        .0
        .saturating_add(first.size.0)
        .max(second.location.0.saturating_add(second.size.0));
    let bottom = first
        .location
        .1
        .saturating_add(first.size.1)
        .max(second.location.1.saturating_add(second.size.1));
    let left = first.location.0.min(second.location.0);
    let top = first.location.1.min(second.location.1);
    LayoutRect::new(
        (left, top),
        (
            right.saturating_sub(left).max(0),
            bottom.saturating_sub(top).max(0),
        ),
    )
}

fn inflate(rect: LayoutRect, amount: i32) -> LayoutRect {
    LayoutRect::new(
        (
            rect.location.0.saturating_sub(amount),
            rect.location.1.saturating_sub(amount),
        ),
        (
            rect.size.0.saturating_add(amount.saturating_mul(2)).max(0),
            rect.size.1.saturating_add(amount.saturating_mul(2)).max(0),
        ),
    )
}

fn scaled_radius(radius: CornerRadius, scale: f64) -> CornerRadius {
    CornerRadius::from_corners(radius.corners().map(|corner| {
        (f64::from(corner) * scale)
            .round()
            .clamp(0.0, f64::from(u16::MAX)) as u16
    }))
}

#[cfg(test)]
mod tests {
    use sweets_config::{CornerRadius, ShadowConfig};

    use super::{draws, geometry};
    use crate::layout::LayoutRect;

    /// Builds the policy through the real Lua boundary, so these bounds are
    /// asserted against what a user can actually write
    fn config(fields: &str) -> ShadowConfig {
        let source = format!("sweets.shadow({{ enabled = true, range = 20, {fields} }})");
        sweets_config::load_source(std::path::Path::new("/test/shadow.lua"), source.as_bytes())
            .expect("the test shadow configuration must load")
            .shadow()
    }

    fn outer() -> LayoutRect {
        LayoutRect::new((100, 200), (400, 300))
    }

    /// The window's content rectangle, four logical pixels of border inside it
    fn content() -> LayoutRect {
        LayoutRect::new((104, 204), (392, 292))
    }

    #[test]
    fn a_plain_shadow_reaches_its_range_on_every_side() {
        let config = config("");
        let support = geometry(outer(), content(), CornerRadius::default(), config).support();
        assert_eq!(support, LayoutRect::new((80, 180), (440, 340)));
    }

    #[test]
    fn an_offset_moves_the_reach_without_changing_its_size() {
        let config = config("offset = { -12, 40 }");
        let support = geometry(outer(), content(), CornerRadius::default(), config).support();
        assert_eq!(support, LayoutRect::new((68, 220), (440, 340)));
        // The shadow has left the window's top edge behind, so a bound over
        // the two together has to reach back up to it
        assert_eq!(
            super::union(outer(), support),
            LayoutRect::new((68, 200), (440, 360))
        );
    }

    #[test]
    fn a_scale_grows_the_shape_about_its_centre_and_scales_the_radius() {
        let shadow = geometry(
            outer(),
            content(),
            CornerRadius::uniform(12),
            config("scale = 1.5"),
        );
        assert_eq!(shadow.shape, LayoutRect::new((0, 125), (600, 450)));
        assert_eq!(shadow.radius, CornerRadius::uniform(24));
        // Same centre as the window it belongs to
        assert_eq!(
            (
                shadow.shape.location.0 + shadow.shape.size.0 / 2,
                shadow.shape.location.1 + shadow.shape.size.1 / 2
            ),
            (
                outer().location.0 + outer().size.0 / 2,
                outer().location.1 + outer().size.1 / 2
            )
        );
    }

    #[test]
    fn a_sharp_shadow_reaches_nothing_outside_its_shape() {
        let shadow = geometry(
            outer(),
            content(),
            CornerRadius::default(),
            config("sharp = true, offset = { 0, 8 }"),
        );
        assert_eq!(shadow.reach, 0);
        assert_eq!(shadow.support(), shadow.shape);
        assert_eq!(shadow.shape, LayoutRect::new((100, 208), (400, 300)));
    }

    #[test]
    fn the_hole_is_the_owner_and_the_shape_is_that_hole_transformed() {
        for fields in ["", "scale = 1.9", "scale = 0.4", "offset = { -30, 12 }"] {
            let shadow = geometry(
                outer(),
                content(),
                CornerRadius::uniform(12),
                config(fields),
            );
            assert_eq!(shadow.hole, outer(), "{fields}");
            assert_eq!(shadow.hole_radius, CornerRadius::uniform(16), "{fields}");
        }
        let scaled = geometry(
            outer(),
            content(),
            CornerRadius::uniform(12),
            config("scale = 1.5"),
        );
        assert_eq!(scaled.radius, CornerRadius::uniform(24));
    }

    /// A border does not round a square corner, so expanding one must not
    /// invent a radius the window itself does not have
    #[test]
    fn a_square_corner_stays_square_through_the_expansion() {
        let radius = CornerRadius::from_corners([0, 12, 0, 12]);
        let shadow = geometry(outer(), content(), radius, config(""));
        assert_eq!(shadow.hole_radius.corners(), [0, 16, 0, 16]);
    }

    #[test]
    fn floating_only_is_overridden_by_a_rule_in_both_directions() {
        let config = config("floating_only = true");
        assert!(!draws(config, None, false));
        assert!(draws(config, None, true));
        assert!(draws(config, Some(true), false));
        assert!(!draws(config, Some(false), true));

        // A policy that can put no pixel on screen refuses every rule
        assert!(!draws(ShadowConfig::default(), Some(true), true));
    }
}
