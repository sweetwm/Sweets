use super::State;
use crate::protocol::session::security;

mod binding_hold;
mod binding_repeat;
mod cursor_visibility;
pub(in crate::protocol) mod dnd;
pub(in crate::protocol) mod drag_scroll;
pub(in crate::protocol) mod extensions;
mod focus;
mod follow;
mod geometry;
pub(in crate::protocol) mod grab;
pub(in crate::protocol) mod hot_corner;
mod keyboard_layout;
pub(in crate::protocol) mod method;
mod picker;
pub(in crate::protocol) mod pointer;
mod pointer_warp;
pub(in crate::protocol) mod seat;
pub(in crate::protocol) mod selection;
pub(in crate::protocol) mod shortcuts;
pub(in crate::protocol) mod synthetic;

use extensions as pointer_extensions;
pub(crate) use focus::KeyboardFocusTarget;
