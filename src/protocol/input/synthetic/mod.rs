use super::State;
use crate::protocol::session::security;

pub(in crate::protocol) mod keyboard;
pub(in crate::protocol) mod pointer;
mod quota;

use quota as virtual_input;
