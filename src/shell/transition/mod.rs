//! Cosmetic transitions over the held presentation.
//!
//! Between two settled desktops something holds what the user sees. These
//! modules are the owners of that interval: a geometry motion carrying a view
//! between two slots, a whole-object visibility transition bringing one into
//! the scene or taking it out, and the group transitions that move a whole
//! workspace at once.
//!
//! They are one family rather than one machine per feature. [`motion`] owns the
//! geometry half for both movement and resize, [`visibility`] owns the
//! whole-object half for opening, closing, minimize and restore, and
//! [`ownership`] names whichever owner currently holds the presentation so that
//! every settle path can release it without enumerating the families.

pub(super) mod minimize;
pub(super) mod motion;
pub(super) mod movement;
pub(super) mod open;
pub(super) mod outgoing;
pub(super) mod ownership;
pub(super) mod profile;
pub(super) mod resize;
pub(super) mod special;
pub(super) mod visibility;
pub(super) mod workspace;
