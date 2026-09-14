//! sweets-owned `xdg-toplevel-icon-v1` support.

mod cache;
mod dispatch;

pub(crate) use cache::{CommittedToplevelIcon, committed_toplevel_icon};
pub(in crate::protocol) use dispatch::ToplevelIconState;
