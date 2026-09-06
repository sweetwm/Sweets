pub(in crate::input) mod inactivity;
pub(in crate::input) mod visibility;

pub(in crate::input) use inactivity::CursorInactivity;
pub(crate) use inactivity::{CursorInactivityDeadline, CursorInactivityTimerUpdate};
pub(in crate::input) use visibility::{CursorHidePolicies, CursorVisibility};
