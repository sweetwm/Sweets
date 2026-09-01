//! Layer-shell surface transitions

use smithay::{output::Output, wayland::shell::wlr_layer::Anchor};
use sweets_config::{
    LayerAnimationSpec, LayerSlideDistance, LayerSlideOrigin, WindowAnimationDirection,
    WindowAnimationDistance, WindowAnimationSpec, WindowAnimationType,
};

use crate::layout::LayoutRect;

mod close;
mod open;

pub(super) use close::LayerCloseTransition;
pub(crate) use close::PendingLayerClose;
pub(super) use open::LayerOpenTransition;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LayerAnimationRefusal {
    Unplaced,
    Layer,
    Rule,
    Disabled,
    Undrawn,
}

impl LayerAnimationRefusal {
    pub(crate) const fn reason(self) -> &'static str {
        match self {
            Self::Unplaced => "the surface is not mapped with a placed geometry",
            Self::Layer => "the surface is not on the top or overlay layer",
            Self::Rule => "a layer_rule turned this surface's animation off",
            Self::Disabled => "layer_close is disabled or has a zero duration",
            Self::Undrawn => "the surface left before its open animation drew a frame",
        }
    }
}

/// The edge an anchor puts a surface against, if it puts it against one
pub(super) fn anchor_direction(anchor: Anchor) -> Option<WindowAnimationDirection> {
    const EDGES: [(Anchor, Anchor, WindowAnimationDirection); 4] = [
        (
            Anchor::TOP,
            Anchor::LEFT.union(Anchor::RIGHT),
            WindowAnimationDirection::Up,
        ),
        (
            Anchor::BOTTOM,
            Anchor::LEFT.union(Anchor::RIGHT),
            WindowAnimationDirection::Down,
        ),
        (
            Anchor::LEFT,
            Anchor::TOP.union(Anchor::BOTTOM),
            WindowAnimationDirection::Left,
        ),
        (
            Anchor::RIGHT,
            Anchor::TOP.union(Anchor::BOTTOM),
            WindowAnimationDirection::Right,
        ),
    ];
    EDGES
        .iter()
        .find(|(edge, perpendicular, _)| anchor == *edge || anchor == edge.union(*perpendicular))
        .map(|(_, _, direction)| *direction)
        .or_else(|| corner_direction(anchor))
}

/// The edge a corner-anchored surface travels from: the horizontal one
fn corner_direction(anchor: Anchor) -> Option<WindowAnimationDirection> {
    const CORNERS: [(Anchor, WindowAnimationDirection); 4] = [
        (
            Anchor::TOP.union(Anchor::LEFT),
            WindowAnimationDirection::Left,
        ),
        (
            Anchor::BOTTOM.union(Anchor::LEFT),
            WindowAnimationDirection::Left,
        ),
        (
            Anchor::TOP.union(Anchor::RIGHT),
            WindowAnimationDirection::Right,
        ),
        (
            Anchor::BOTTOM.union(Anchor::RIGHT),
            WindowAnimationDirection::Right,
        ),
    ];
    CORNERS
        .iter()
        .find(|(corner, _)| anchor == *corner)
        .map(|(_, direction)| *direction)
}

/// How a layer slide's origin resolved, which is what the admission log has to
/// name
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum LayerSlideResolution {
    /// The origin named a direction outright, so the anchor was not consulted
    Fixed,
    /// `auto`, and the anchor named an edge
    Anchor,
    /// `auto`, and the anchor named none, so the slide took the default axis
    Fallback,
}

impl LayerSlideResolution {
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Anchor => "anchor",
            Self::Fallback => "default",
        }
    }
}

/// The `layer_rule` overrides one record contributes to its own slide
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct LayerSlideRule {
    pub(super) origin: Option<LayerSlideOrigin>,
    pub(super) distance: Option<LayerSlideDistance>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct LayerSlideBounds {
    surface: LayoutRect,
    /// The output pacing the transition, whose edge the surface must clear
    output: LayoutRect,
}

impl LayerSlideBounds {
    pub(super) fn new(surface: LayoutRect, output: &Output) -> Self {
        let bounds = super::scene::output_bounds(output);
        Self {
            surface,
            output: LayoutRect::new((bounds.loc.x, bounds.loc.y), (bounds.size.w, bounds.size.h)),
        }
    }

    /// How far this surface must travel to leave the output entirely
    fn clearing(self, direction: WindowAnimationDirection) -> WindowAnimationDistance {
        let (left, top) = self.surface.location;
        let right = left.saturating_add(self.surface.size.0);
        let bottom = top.saturating_add(self.surface.size.1);
        let (output_left, output_top) = self.output.location;
        let output_right = output_left.saturating_add(self.output.size.0);
        let output_bottom = output_top.saturating_add(self.output.size.1);
        let travel = match direction {
            WindowAnimationDirection::Up => bottom.saturating_sub(output_top),
            WindowAnimationDirection::Down => output_bottom.saturating_sub(top),
            WindowAnimationDirection::Left => right.saturating_sub(output_left),
            WindowAnimationDirection::Right => output_right.saturating_sub(left),
        };
        // A surface already outside the edge it travels toward needs no travel
        // at all, which a negative value is exactly saying
        WindowAnimationDistance::resolved(travel.max(0).unsigned_abs())
    }
}

/// One layer surface's configured animation, resolved against its `layer_rule`
/// override, its anchor and its geometry
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ResolvedLayerSlide {
    pub(super) spec: WindowAnimationSpec,
    pub(super) slide_fades: bool,
    pub(super) resolution: LayerSlideResolution,
    pub(super) distance: LayerSlideDistance,
}

/// Resolves one surface's animation against its rule overrides, its anchor and
/// its geometry
pub(super) fn resolve_layer_slide(
    spec: LayerAnimationSpec,
    rule: LayerSlideRule,
    anchor: Anchor,
    bounds: LayerSlideBounds,
) -> ResolvedLayerSlide {
    let spec = rule.origin.map_or(spec, |origin| spec.with_origin(origin));
    let spec = rule
        .distance
        .map_or(spec, |distance| spec.with_distance(distance));
    let edge = anchor_direction(anchor);
    let resolution = match spec.origin() {
        LayerSlideOrigin::Fixed(_) => LayerSlideResolution::Fixed,
        LayerSlideOrigin::Anchor if edge.is_some() => LayerSlideResolution::Anchor,
        LayerSlideOrigin::Anchor => LayerSlideResolution::Fallback,
    };
    ResolvedLayerSlide {
        spec: spec.resolved(edge, |direction| bounds.clearing(direction)),
        slide_fades: spec.slide_fades(),
        resolution,
        distance: spec.distance(),
    }
}

pub(super) fn projected_alpha(effect: WindowAnimationType, alpha: f32, slide_fades: bool) -> f32 {
    if effect == WindowAnimationType::Slide && !slide_fades {
        1.0
    } else {
        alpha
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct SlideTravel {
    pub(super) direction: Option<&'static str>,
    pub(super) distance: Option<u32>,
    pub(super) distance_origin: Option<&'static str>,
}

impl SlideTravel {
    pub(super) fn of(spec: WindowAnimationSpec, distance: LayerSlideDistance) -> Self {
        if spec.effect() != WindowAnimationType::Slide {
            return Self::default();
        }
        Self {
            direction: Some(spec.direction().name()),
            distance: Some(spec.distance().value()),
            distance_origin: Some(distance.kind()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Anchor, LayerSlideBounds, LayoutRect, WindowAnimationDirection, anchor_direction};

    impl LayerSlideBounds {
        /// The two rectangles directly, since a test has no live `Output`
        fn of(surface: LayoutRect, output: LayoutRect) -> Self {
            Self { surface, output }
        }
    }

    #[test]
    fn an_auto_distance_carries_the_surface_clear_of_the_edge() {
        use WindowAnimationDirection::{Down, Left, Right, Up};

        let output = LayoutRect::new((0, 0), (2560, 1440));
        let banner = LayerSlideBounds::of(LayoutRect::new((2140, 20), (400, 120)), output);
        assert_eq!(banner.clearing(Right).value(), 420);
        assert_eq!(banner.clearing(Left).value(), 2540);
        assert_eq!(banner.clearing(Up).value(), 140);
        assert_eq!(banner.clearing(Down).value(), 1420);

        let launcher = LayerSlideBounds::of(LayoutRect::new((880, 420), (800, 600)), output);
        assert_eq!(launcher.clearing(Down).value(), 1020);
        assert_eq!(launcher.clearing(Up).value(), 1020);

        let gone = LayerSlideBounds::of(LayoutRect::new((-500, 20), (400, 120)), output);
        assert_eq!(gone.clearing(Left).value(), 0);
    }

    #[test]
    fn an_auto_distance_is_measured_in_global_coordinates() {
        use WindowAnimationDirection::{Down, Left, Right, Up};

        let output = LayoutRect::new((2560, 0), (1920, 1080));
        let banner = LayerSlideBounds::of(LayoutRect::new((4060, 20), (400, 120)), output);
        assert_eq!(banner.clearing(Right).value(), 420);
        assert_eq!(banner.clearing(Left).value(), 1900);
        assert_eq!(banner.clearing(Up).value(), 140);
        assert_eq!(banner.clearing(Down).value(), 1060);
    }

    #[test]
    fn anchor_names_the_edge_a_slide_travels_from() {
        use WindowAnimationDirection::{Down, Left, Right, Up};

        for (anchor, direction) in [
            (Anchor::TOP, Up),
            (Anchor::BOTTOM, Down),
            (Anchor::LEFT, Left),
            (Anchor::RIGHT, Right),
            (Anchor::TOP.union(Anchor::LEFT).union(Anchor::RIGHT), Up),
            (
                Anchor::BOTTOM.union(Anchor::LEFT).union(Anchor::RIGHT),
                Down,
            ),
            (Anchor::LEFT.union(Anchor::TOP).union(Anchor::BOTTOM), Left),
            (
                Anchor::RIGHT.union(Anchor::TOP).union(Anchor::BOTTOM),
                Right,
            ),
        ] {
            assert_eq!(anchor_direction(anchor), Some(direction), "{anchor:?}");
        }

        // A corner resolves to its horizontal edge
        for (anchor, direction) in [
            (Anchor::TOP.union(Anchor::LEFT), Left),
            (Anchor::TOP.union(Anchor::RIGHT), Right),
            (Anchor::BOTTOM.union(Anchor::LEFT), Left),
            (Anchor::BOTTOM.union(Anchor::RIGHT), Right),
        ] {
            assert_eq!(anchor_direction(anchor), Some(direction), "{anchor:?}");
        }

        for anchor in [
            Anchor::empty(),
            Anchor::all(),
            Anchor::TOP.union(Anchor::BOTTOM),
            Anchor::LEFT.union(Anchor::RIGHT),
        ] {
            assert_eq!(anchor_direction(anchor), None, "{anchor:?}");
        }
    }
}
