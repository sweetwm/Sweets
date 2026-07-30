use super::State;
use crate::protocol::{
    ActivePopupGrab,
    input::{extensions as pointer_extensions, grab as window_grab},
};

pub(in crate::protocol) mod decoration;
pub(in crate::protocol) mod foreign;
pub(in crate::protocol) mod layer;
pub(in crate::protocol) mod xdg;
