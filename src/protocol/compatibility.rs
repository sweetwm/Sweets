use smithay::{delegate_presentation, delegate_viewporter};

use super::State;

delegate_presentation!(State);
delegate_viewporter!(State);
