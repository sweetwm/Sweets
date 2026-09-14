//! filtered `ext-background-effect-v1` support and committed region access.

mod cache;
mod dispatch;
mod region;

pub(crate) use cache::{committed_blur_region_for_render, surface_tree_has_blur};
pub(crate) use dispatch::BackgroundEffectState;
