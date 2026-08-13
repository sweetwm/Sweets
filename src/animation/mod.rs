#![allow(
    dead_code,
    reason = "Phase 9 Slice 1 keeps the timing core disconnected until Slice 2"
)]
#![allow(
    unused_imports,
    reason = "Slice 1 defines the animation module boundary before runtime consumers exist"
)]

mod bezier;
mod clock;
mod geometry;
mod timeline;

pub(crate) use bezier::{BezierError, CubicBezier, TimingFunction};
pub(crate) use clock::{AnimationFrame, AnimationFrameSet, AnimationFrameSetError};
pub(crate) use geometry::{
    GeometryError, GeometryPoint, GeometryRect, GeometrySize, PixelPoint, PixelRect, PixelSize,
    interpolate_rect, round_rect,
};
pub(crate) use timeline::{Timeline, TimelineError};
