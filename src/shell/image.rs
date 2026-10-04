//! which object a renderer-owned image belongs to.

use crate::{animation::TransitionGeneration, desktop::ViewId, shell::layer::LayerId};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum ImageId {
    View(ViewId),
    Layer(LayerId),
    ResizeSource(ViewId, TransitionGeneration),
}

impl From<ViewId> for ImageId {
    fn from(view_id: ViewId) -> Self {
        Self::View(view_id)
    }
}

impl From<LayerId> for ImageId {
    fn from(layer_id: LayerId) -> Self {
        Self::Layer(layer_id)
    }
}
