//! Which object a renderer-owned image belongs to.
//!
//! The renderer caches one image per object it draws, so a transition can
//! animate something that has left the scene. That was a [`ViewId`] while
//! managed windows were the only objects with transitions; a layer-shell
//! surface closing needs the same image and has no `ViewId`, so the identity
//! admits both rather than the renderer growing a second, parallel cache.

use crate::{desktop::ViewId, shell::layer::LayerId};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum ImageId {
    View(ViewId),
    Layer(LayerId),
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
