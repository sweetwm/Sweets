//! Layer-shell surface transitions

use smithay::wayland::shell::wlr_layer::Anchor;
use sweets_config::WindowAnimationDirection;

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
    /// `background` and `bottom` roots feed the optimized blur source, which an
    /// animating root would invalidate every frame on every output sampling it.
    /// That cost is unmeasured and the population that wants an animation is
    /// not there
    Layer,
    /// A `layer_rule` turned this surface's animation off
    Rule,
    /// Close only: nothing is configured that could animate one.
    ///
    /// Named rather than returned silently, because this is the state a user
    /// who turned the feature off is in, and it has to be distinguishable from
    /// a surface that was refused on its own merits
    Disabled,
    /// Close only: the surface left before its open animation had drawn one
    /// frame.
    ///
    /// A close travels out of a renderer-owned image, and an opening that has
    /// never been accepted has produced none. An opening that *has* been drawn
    /// is not refused: its accepted pose is what the image, the retained
    /// backdrop and the last frame all describe, so the close freezes that
    /// rectangle and travels from it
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

/// The edge an anchor puts a surface against, if it puts it against one.
///
/// An exclusive zone is only meaningful for a surface anchored to one edge, or
/// to that edge plus both perpendicular ones, and this asks the same question:
/// whether the surface lies along a single edge. Any other anchor - unanchored,
/// a corner, all four - is against none, and a slide has no edge to derive.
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
}
