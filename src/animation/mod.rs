#[allow(
    dead_code,
    reason = "Phase 9 consumes the bounded timing API incrementally across visual-effect slices"
)]
mod bezier;
#[allow(
    dead_code,
    reason = "Phase 9 consumes the frozen-frame API incrementally across backend slices"
)]
mod clock;
#[allow(
    dead_code,
    reason = "Phase 9 consumes checked geometry types incrementally across effect slices"
)]
mod geometry;
#[allow(
    dead_code,
    reason = "Slice 2 keeps transition creation test-only until Slice 3 connects transaction handoff"
)]
mod state;
#[allow(
    dead_code,
    reason = "Phase 9 consumes timeline restart and inspection APIs in later interruption slices"
)]
mod timeline;

#[allow(
    unused_imports,
    reason = "Phase 9 keeps one internal timing boundary while later slices gain consumers"
)]
pub(crate) use bezier::{BezierError, CubicBezier, TimingFunction};
#[allow(
    unused_imports,
    reason = "Phase 9 keeps one internal frame boundary while later slices gain consumers"
)]
pub(crate) use clock::{AnimationFrame, AnimationFrameSet, AnimationFrameSetError};
#[allow(
    unused_imports,
    reason = "Phase 9 keeps one internal geometry boundary while later slices gain consumers"
)]
pub(crate) use geometry::{
    AxisAnchor, GeometryError, GeometryPoint, GeometryRect, GeometrySize, NaturalPixelAnchor,
    NaturalPixelPlacement, PixelPoint, PixelRect, PixelSize, disjoint_reveal, interpolate_rect,
    round_rect,
};
#[allow(
    unused_imports,
    reason = "Slice 2 exports the internal handoff types that Slice 3 will consume"
)]
pub(crate) use state::{
    AnimationContinuation, AnimationDemand, AnimationError, AnimationFamily, AnimationFrameEvent,
    AnimationInteraction, AnimationLifecycleStats, AnimationOwnership, AnimationProjection,
    AnimationState, AnimationTarget, AnimationTransitionDescriptor, TransitionId, TransitionOutput,
    animation_continuation,
};
pub(crate) use timeline::{Timeline, TimelineError};
