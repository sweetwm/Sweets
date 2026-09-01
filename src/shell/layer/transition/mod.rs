//! Layer-shell surface transitions

use smithay::wayland::shell::wlr_layer::Anchor;
use sweets_config::{
    LayerAnimationSpec, LayerSlideOrigin, WindowAnimationDirection, WindowAnimationSpec,
    WindowAnimationType,
};

mod close;
mod open;

pub(super) use close::LayerCloseTransition;
pub(crate) use close::PendingLayerClose;
pub(super) use open::LayerOpenTransition;

/// Why one layer surface will not animate
///
/// Each names itself in the admission log, because a dropped animation is
/// invisible in a settled frame and "it stopped animating" has to be answerable
/// without a capture
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LayerAnimationRefusal {
    /// Not mapped, or not yet placed on an output with a geometry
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
///
/// A derived direction and one that fell back to the default axis are the same
/// value afterwards, so the resolved spec cannot answer this on its own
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

/// One layer surface's configured animation, resolved against its `layer_rule`
/// override and its anchor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ResolvedLayerSlide {
    /// The whole-object visual the shared machine runs
    pub(super) spec: WindowAnimationSpec,
    /// Whether a slide also fades, which the visual cannot carry
    pub(super) slide_fades: bool,
    /// How the origin resolved, which the resolved spec cannot answer
    pub(super) resolution: LayerSlideResolution,
}

/// Resolves one surface's animation against its rule override and its anchor.
///
/// Both halves resolve identically, so a surface slides back out the way it
/// came in and fades on the way out exactly if it faded on the way in.
pub(super) fn resolve_layer_slide(
    spec: LayerAnimationSpec,
    rule: Option<LayerSlideOrigin>,
    anchor: Anchor,
) -> ResolvedLayerSlide {
    // A rule replaces the configured origin before resolution, so a rule naming
    // an edge beats the anchor and a rule naming `auto` beats a globally fixed
    // direction.
    let spec = rule.map_or(spec, |origin| spec.with_origin(origin));
    let edge = anchor_direction(anchor);
    let resolution = match spec.origin() {
        LayerSlideOrigin::Fixed(_) => LayerSlideResolution::Fixed,
        LayerSlideOrigin::Anchor if edge.is_some() => LayerSlideResolution::Anchor,
        LayerSlideOrigin::Anchor => LayerSlideResolution::Fallback,
    };
    ResolvedLayerSlide {
        spec: spec.resolved(edge),
        slide_fades: spec.slide_fades(),
        resolution,
    }
}

/// The alpha one layer sample contributes, which is the one thing these two
/// families project differently from every other user of the shared machine.
///
/// A slide travels in from beyond the edge it is anchored to, already whole, so
/// it holds its surface opaque and `slide` reads as travel rather than as a
/// fade that happens to move. `slide_fade` opts back into the alpha the shared
/// machine is already producing. Every other visual is a fade and always takes
/// it.
///
/// The backdrop is unaffected either way. It travels with the sample and never
/// takes its alpha, because scaling a blurred copy over a sharp one reads as no
/// blur early in the transition and as a double image wherever the source has
/// structure - which was measured on both halves before this option existed.
pub(super) fn projected_alpha(effect: WindowAnimationType, alpha: f32, slide_fades: bool) -> f32 {
    if effect == WindowAnimationType::Slide && !slide_fades {
        1.0
    } else {
        alpha
    }
}

/// The direction a slide travels from, for the admission log.
///
/// `None` for anything that is not a slide: a fade does not travel, and its
/// spec carries a resolved direction all the same
pub(super) fn slide_direction(spec: WindowAnimationSpec) -> Option<&'static str> {
    (spec.effect() == WindowAnimationType::Slide).then(|| spec.direction().name())
}

#[cfg(test)]
mod tests {
    use super::{Anchor, WindowAnimationDirection, anchor_direction};

    /// The whole derivation table, because every entry is a visible product
    /// decision and a wrong one is invisible in a settled frame: the surface
    /// still arrives, just from the wrong side or not travelling at all
    #[test]
    fn anchor_names_the_edge_a_slide_travels_from() {
        use WindowAnimationDirection::{Down, Left, Right, Up};

        // One edge, and that edge spanning the output between its two
        // perpendicular ones. Both are a surface lying along one edge.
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

        // A corner resolves to its horizontal edge.
        for (anchor, direction) in [
            (Anchor::TOP.union(Anchor::LEFT), Left),
            (Anchor::TOP.union(Anchor::RIGHT), Right),
            (Anchor::BOTTOM.union(Anchor::LEFT), Left),
            (Anchor::BOTTOM.union(Anchor::RIGHT), Right),
        ] {
            assert_eq!(anchor_direction(anchor), Some(direction), "{anchor:?}");
        }

        // Against no edge, which the caller resolves to the default axis. Two
        // opposite edges are the one that a corner rule written as "exactly two
        // anchors" would get wrong: the surface spans the output between them
        // and lies along neither.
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
