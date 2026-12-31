use super::State;
use crate::protocol::{input::extensions as pointer_extensions, session::security};

pub(in crate::protocol) mod frame;
pub(in crate::protocol) mod gamma;
pub(in crate::protocol) mod lifecycle;
pub(in crate::protocol) mod management;
pub(in crate::protocol) mod power;
pub(in crate::protocol) mod render;
