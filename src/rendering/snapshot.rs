use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

use smithay::{
    backend::renderer::{
        Color32F, Texture,
        element::{
            Element, Id, Kind,
            solid::SolidColorRenderElement,
            surface::{WaylandSurfaceRenderElement, WaylandSurfaceTexture},
            texture::{TextureBuffer, TextureRenderElement},
            utils::CropRenderElement,
        },
        gles::{GlesRenderer, GlesTexture},
        utils::CommitCounter,
    },
    utils::{Logical, Physical, Point, Rectangle, Size},
};

use crate::desktop::ViewId;

use super::SceneRenderElement;

pub(super) struct CloseSnapshotCache {
    snapshots: RefCell<HashMap<ViewId, Vec<CachedRenderElement>>>,
}

pub(super) struct SnapshotRefresh {
    enabled: bool,
    entries: HashMap<ViewId, Vec<CachedRenderElement>>,
    retained: HashSet<ViewId>,
}

enum CachedRenderElement {
    Texture {
        buffer: TextureBuffer<GlesTexture>,
        location: Point<f64, Physical>,
        src: Rectangle<f64, Logical>,
        size: Size<i32, Logical>,
        clip: Rectangle<i32, Physical>,
    },
    Border {
        id: Id,
        commit: CommitCounter,
        geometry: Rectangle<i32, Physical>,
    },
    Solid {
        id: Id,
        commit: CommitCounter,
        color: Color32F,
        geometry: Rectangle<i32, Physical>,
    },
}

impl CloseSnapshotCache {
    pub(super) fn new() -> Self {
        Self {
            snapshots: RefCell::new(HashMap::new()),
        }
    }

    pub(super) fn render(
        &self,
        view_id: ViewId,
        output_scale: f64,
        border_color: Color32F,
    ) -> Vec<SceneRenderElement> {
        self.snapshots
            .borrow()
            .get(&view_id)
            .into_iter()
            .flatten()
            .filter_map(|element| element.render(output_scale, border_color))
            .collect()
    }

    pub(super) fn finish_refresh(&self, refresh: SnapshotRefresh) {
        if !refresh.enabled {
            return;
        }
        let mut snapshots = self.snapshots.borrow_mut();
        for (owner, elements) in refresh.entries {
            if !elements.is_empty() {
                snapshots.insert(owner, elements);
            }
        }
        snapshots.retain(|owner, _| refresh.retained.contains(owner));
    }
}

impl SnapshotRefresh {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            entries: HashMap::new(),
            retained: HashSet::new(),
        }
    }

    pub(super) fn retain(&mut self, owner: ViewId) {
        if self.enabled {
            self.retained.insert(owner);
        }
    }

    pub(super) fn cache_border(
        &mut self,
        owner: Option<ViewId>,
        id: Id,
        commit: CommitCounter,
        geometry: Rectangle<i32, Physical>,
    ) {
        let Some(owner) = owner.filter(|_| self.enabled) else {
            return;
        };
        self.retained.insert(owner);
        self.entries
            .entry(owner)
            .or_default()
            .push(CachedRenderElement::Border {
                id,
                commit,
                geometry,
            });
    }

    pub(super) fn cache_surface(
        &mut self,
        owner: Option<ViewId>,
        renderer: &GlesRenderer,
        elements: &[WaylandSurfaceRenderElement<GlesRenderer>],
        output_scale: f64,
        clip: Rectangle<i32, Physical>,
    ) {
        let Some(owner) = owner.filter(|_| self.enabled) else {
            return;
        };
        self.retained.insert(owner);
        self.entries
            .entry(owner)
            .or_default()
            .extend(elements.iter().filter_map(|element| {
                CachedRenderElement::from_surface(renderer, element, output_scale, clip)
            }));
    }
}

impl CachedRenderElement {
    fn from_surface(
        renderer: &GlesRenderer,
        element: &WaylandSurfaceRenderElement<GlesRenderer>,
        output_scale: f64,
        clip: Rectangle<i32, Physical>,
    ) -> Option<Self> {
        let geometry = element.geometry(output_scale.into());
        match element.texture() {
            WaylandSurfaceTexture::Texture(texture) => Some(Self::Texture {
                buffer: TextureBuffer::from_texture(
                    renderer,
                    texture.clone(),
                    buffer_scale(element, texture),
                    element.transform(),
                    None,
                ),
                location: geometry.loc.to_f64(),
                src: element.view().src,
                size: element.view().dst,
                clip,
            }),
            WaylandSurfaceTexture::SolidColor(color) => Some(Self::Solid {
                id: element.id().clone(),
                commit: element.current_commit(),
                color: *color,
                geometry,
            }),
        }
    }

    fn render(&self, output_scale: f64, border_color: Color32F) -> Option<SceneRenderElement> {
        match self {
            Self::Texture {
                buffer,
                location,
                src,
                size,
                clip,
            } => {
                let element = TextureRenderElement::from_texture_buffer(
                    *location,
                    buffer,
                    None,
                    Some(*src),
                    Some(*size),
                    Kind::Unspecified,
                );
                CropRenderElement::from_element(element, output_scale, *clip)
                    .map(SceneRenderElement::from)
            }
            Self::Border {
                id,
                commit,
                geometry,
                ..
            } => Some(
                SolidColorRenderElement::new(
                    id.clone(),
                    *geometry,
                    *commit,
                    border_color,
                    Kind::Unspecified,
                )
                .into(),
            ),
            Self::Solid {
                id,
                commit,
                color,
                geometry,
            } => Some(
                SolidColorRenderElement::new(
                    id.clone(),
                    *geometry,
                    *commit,
                    *color,
                    Kind::Unspecified,
                )
                .into(),
            ),
        }
    }
}

fn buffer_scale(element: &WaylandSurfaceRenderElement<GlesRenderer>, texture: &GlesTexture) -> i32 {
    let logical = element.buffer_size();
    let buffer = texture.size();
    let scale = if element.transform().degrees() % 180 == 90 {
        buffer.h.checked_div(logical.w)
    } else {
        buffer.w.checked_div(logical.w)
    };
    scale.unwrap_or(1).max(1)
}
