use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

use smithay::{
    backend::renderer::{
        Color32F, ContextId, Renderer, Texture,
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

use crate::{
    animation::TransitionId,
    desktop::ViewId,
    shell::{SceneBorder, SceneSnapshot},
};

use super::{
    SceneRenderElement,
    rounding::{
        RoundedBorderRenderElement, RoundedColorRenderElement, RoundedTextureRenderElement,
        TextureRoundingMapping, shaders, will_clip,
    },
};

pub(crate) struct SceneSnapshotCache {
    snapshots: RefCell<HashMap<(ViewId, String), CachedSnapshot>>,
    frozen: RefCell<HashMap<(TransitionId, ViewId, String), CachedSnapshot>>,
    failures: RefCell<HashSet<TransitionId>>,
}

pub(super) struct SnapshotRefresh {
    enabled: bool,
    output_name: String,
    entries: HashMap<(ViewId, String), CachedSnapshot>,
    retained: HashSet<ViewId>,
}

pub(super) struct SnapshotSurfacePresentation {
    pub(super) clip: Rectangle<i32, Physical>,
    pub(super) rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    pub(super) opacity: f32,
}

struct SnapshotRenderContext<'a> {
    output_scale: f64,
    border_color: Color32F,
    white: &'a smithay::backend::renderer::element::memory::MemoryRenderBuffer,
    compositor_alpha_scale: f32,
    captured_scale: f64,
    offset: Point<i32, Physical>,
    clip: Option<Rectangle<i32, Physical>>,
    include_border: bool,
}

#[derive(Clone, Default)]
struct CachedSnapshot {
    context: Option<ContextId<GlesTexture>>,
    output_scale: Option<f64>,
    elements: Vec<CachedRenderElement>,
    opacity: Option<f32>,
}

#[derive(Clone)]
enum CachedRenderElement {
    Texture {
        buffer: TextureBuffer<GlesTexture>,
        location: Point<f64, Physical>,
        alpha: f32,
        src: Rectangle<f64, Logical>,
        size: Size<i32, Logical>,
        clip: Rectangle<i32, Physical>,
        rounding: Option<(Rectangle<f64, Logical>, [f32; 4], TextureRoundingMapping)>,
    },
    Border {
        id: Id,
        commit: CommitCounter,
        geometry: Rectangle<i32, Physical>,
        logical_size: Size<i32, Logical>,
        shape: Rectangle<f64, Logical>,
        radius: [f32; 4],
        ring: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    },
    Solid {
        id: Id,
        commit: CommitCounter,
        color: Color32F,
        alpha: f32,
        geometry: Rectangle<i32, Physical>,
        logical_size: Size<i32, Logical>,
        rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    },
}

impl SceneSnapshotCache {
    pub(crate) fn new() -> Self {
        Self {
            snapshots: RefCell::new(HashMap::new()),
            frozen: RefCell::new(HashMap::new()),
            failures: RefCell::new(HashSet::new()),
        }
    }

    pub(super) fn render(
        &self,
        renderer: &mut GlesRenderer,
        snapshot: &SceneSnapshot,
        output_geometry: Rectangle<i32, Logical>,
        output_scale: f64,
        white: &smithay::backend::renderer::element::memory::MemoryRenderBuffer,
    ) -> Vec<SceneRenderElement> {
        self.prepare_frozen(snapshot);
        let cached = if let Some(transition) = snapshot.transition {
            let key = (
                transition,
                snapshot.view_id,
                snapshot.source_output_name.clone(),
            );
            self.frozen.borrow().get(&key).cloned()
        } else {
            self.snapshots
                .borrow()
                .get(&(snapshot.view_id, snapshot.source_output_name.clone()))
                .cloned()
        };
        let Some(cached) = cached else {
            return Vec::new();
        };
        if cached.context.as_ref() != Some(&renderer.context_id()) {
            return Vec::new();
        }
        let captured = cached.opacity.unwrap_or(snapshot.opacity);
        let alpha_scale = compositor_alpha_scale(captured, snapshot.opacity);
        let Some(captured_scale) = cached.output_scale else {
            return Vec::new();
        };
        let logical_offset =
            snapshot.translation + snapshot.source_output_origin - output_geometry.loc;
        let offset = logical_offset.to_physical_precise_round(output_scale);
        let clip = snapshot.clip.map(|mut clip| {
            clip.loc -= output_geometry.loc;
            clip.to_physical_precise_round(output_scale)
        });
        cached
            .elements
            .iter()
            .filter_map(|element| {
                element.render(
                    renderer,
                    SnapshotRenderContext {
                        output_scale,
                        border_color: snapshot.border_color,
                        white,
                        compositor_alpha_scale: alpha_scale,
                        captured_scale,
                        offset,
                        clip,
                        include_border: snapshot.include_border,
                    },
                )
            })
            .collect()
    }

    pub(super) fn prepare_frozen(&self, snapshot: &SceneSnapshot) {
        let Some(transition) = snapshot.transition else {
            return;
        };
        if self.failures.borrow().contains(&transition) {
            return;
        }
        let key = (
            transition,
            snapshot.view_id,
            snapshot.source_output_name.clone(),
        );
        if self.frozen.borrow().contains_key(&key) {
            return;
        }
        let source_key = (snapshot.view_id, snapshot.source_output_name.clone());
        let inherited = snapshot
            .source_transition
            .and_then(|source_transition| {
                self.frozen
                    .borrow()
                    .get(&(
                        source_transition,
                        snapshot.view_id,
                        snapshot.source_output_name.clone(),
                    ))
                    .cloned()
            })
            .or_else(|| {
                snapshot.source_transition?;
                self.frozen
                    .borrow()
                    .iter()
                    .filter(|((_, view, output), _)| {
                        *view == snapshot.view_id && output == &snapshot.source_output_name
                    })
                    .max_by_key(|((transition, _, _), _)| transition.value())
                    .map(|(_, cached)| cached.clone())
            });
        // An interrupted resize explicitly names its immutable predecessor.
        // Prefer that lineage over the ordinary entry, which may now contain
        // the disjoint live-target reveal retained for close flattening.
        let source = inherited.or_else(|| self.snapshots.borrow().get(&source_key).cloned());
        let Some(source) = source else {
            return;
        };
        let mut frozen = self.frozen.borrow_mut();
        if frozen.len() >= 256 {
            let threshold = transition.value().saturating_sub(128);
            frozen.retain(|(known, _, _), _| known.value() >= threshold);
        }
        frozen.insert(key, source);
    }

    pub(super) fn snapshot_ready(&self, renderer: &GlesRenderer, snapshot: &SceneSnapshot) -> bool {
        let Some(transition) = snapshot.transition else {
            return true;
        };
        if self.failures.borrow().contains(&transition) {
            return false;
        }
        self.prepare_frozen(snapshot);
        let key = (
            transition,
            snapshot.view_id,
            snapshot.source_output_name.clone(),
        );
        if self
            .frozen
            .borrow()
            .get(&key)
            .is_some_and(|cached| cached.context.as_ref() == Some(&renderer.context_id()))
        {
            return true;
        }
        if self.failures.borrow_mut().insert(transition) {
            tracing::warn!(
                transition = transition.value(),
                view = ?snapshot.view_id,
                output = snapshot.output_name,
                "animation snapshot unavailable; rendering the safe fallback"
            );
        }
        false
    }

    pub(super) fn finish_refresh(&self, refresh: SnapshotRefresh) {
        if !refresh.enabled {
            return;
        }
        let mut snapshots = self.snapshots.borrow_mut();
        for (owner, snapshot) in refresh.entries {
            if !snapshot.elements.is_empty()
                && snapshot.opacity.is_some()
                && snapshot.context.is_some()
                && snapshot.output_scale.is_some()
            {
                snapshots.insert(owner, snapshot);
            }
        }
        snapshots.retain(|(owner, output), _| {
            output != &refresh.output_name || refresh.retained.contains(owner)
        });
    }

    pub(super) fn release(&self) {
        self.snapshots.borrow_mut().clear();
        self.frozen.borrow_mut().clear();
        self.failures.borrow_mut().clear();
    }

    pub(super) fn retain_frozen(&self, transitions: &[TransitionId]) {
        self.frozen
            .borrow_mut()
            .retain(|(transition, _, _), _| transitions.contains(transition));
        self.failures
            .borrow_mut()
            .retain(|transition| transitions.contains(transition));
    }
}

impl SnapshotRefresh {
    pub(super) fn new(enabled: bool, output_name: &str) -> Self {
        Self {
            enabled,
            output_name: output_name.to_owned(),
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
        border: SceneBorder,
        geometry: Rectangle<i32, Physical>,
        shape: Rectangle<f64, Logical>,
        radius: [f32; 4],
        ring: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    ) {
        let Some(owner) = owner.filter(|_| self.enabled) else {
            return;
        };
        let logical_size = if ring.is_some() {
            border.shape.size
        } else {
            border.geometry.size
        };
        self.retained.insert(owner);
        self.entries
            .entry((owner, self.output_name.clone()))
            .or_default()
            .elements
            .push(CachedRenderElement::Border {
                id: border.id,
                commit: border.commit,
                geometry,
                logical_size,
                shape,
                radius,
                ring,
            });
    }

    pub(super) fn cache_surface<'a>(
        &mut self,
        owner: Option<ViewId>,
        renderer: &GlesRenderer,
        elements: impl Iterator<Item = &'a WaylandSurfaceRenderElement<GlesRenderer>>,
        output_scale: f64,
        presentation: SnapshotSurfacePresentation,
    ) {
        let Some(owner) = owner.filter(|_| self.enabled) else {
            return;
        };
        self.retained.insert(owner);
        let entry = self
            .entries
            .entry((owner, self.output_name.clone()))
            .or_default();
        entry.context = Some(renderer.context_id());
        entry.output_scale = Some(output_scale);
        entry.opacity = Some(presentation.opacity);
        entry.elements.extend(elements.filter_map(|element| {
            CachedRenderElement::from_surface(
                renderer,
                element,
                output_scale,
                presentation.clip,
                presentation.rounding,
            )
        }));
    }
}

impl CachedRenderElement {
    fn from_surface(
        renderer: &GlesRenderer,
        element: &WaylandSurfaceRenderElement<GlesRenderer>,
        output_scale: f64,
        clip: Rectangle<i32, Physical>,
        rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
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
                alpha: element.alpha(),
                src: element.view().src,
                size: element.view().dst,
                clip,
                rounding: rounding.map(|(shape, radius)| {
                    (shape, radius, TextureRoundingMapping::from_surface(element))
                }),
            }),
            WaylandSurfaceTexture::SolidColor(color) => Some(Self::Solid {
                id: element.id().clone(),
                commit: element.current_commit(),
                color: *color,
                alpha: element.alpha(),
                geometry,
                logical_size: element.view().dst,
                rounding,
            }),
        }
    }

    fn render(
        &self,
        renderer: &mut GlesRenderer,
        context: SnapshotRenderContext<'_>,
    ) -> Option<SceneRenderElement> {
        let SnapshotRenderContext {
            output_scale,
            border_color,
            white,
            compositor_alpha_scale,
            captured_scale,
            offset,
            clip: presentation_clip,
            include_border,
        } = context;
        let logical_offset = Point::<f64, Logical>::from((
            f64::from(offset.x) / output_scale,
            f64::from(offset.y) / output_scale,
        ));
        match self {
            Self::Texture {
                buffer,
                location,
                alpha,
                src,
                size,
                clip,
                rounding,
            } => {
                let location =
                    rescale_point(*location, captured_scale, output_scale) + offset.to_f64();
                let mut clip = rescale_rect(*clip, captured_scale, output_scale);
                clip.loc += offset;
                // Resize sources retain complete client textures from the
                // source output and supply a current global content/reveal
                // clip. Using that clip directly lets the same natural pixels
                // cross an output edge without inheriting the old output's
                // physical intersection. Close snapshots have no explicit
                // clip and retain their captured owner-bound clip.
                if let Some(presentation_clip) = presentation_clip {
                    clip = presentation_clip;
                }
                let element = TextureRenderElement::from_texture_buffer(
                    location,
                    buffer,
                    Some(*alpha * compositor_alpha_scale),
                    Some(*src),
                    Some(*size),
                    Kind::Unspecified,
                );
                let rounding = rounding.map(|(mut shape, radius, mapping)| {
                    shape.loc += logical_offset;
                    (shape, radius, mapping)
                });
                if let Some((shape, radius, mapping)) = rounding
                    && will_clip(&element, output_scale, shape, radius)
                    && let (Some(shader), _, _) = shaders(renderer)
                {
                    let rounded = RoundedTextureRenderElement::from_snapshot(
                        element,
                        output_scale,
                        shape,
                        radius,
                        mapping,
                        shader,
                    );
                    // The rounded shader owns the fitted corner mask; the
                    // outer crop still owns the resize reveal. Keeping both
                    // wrappers prevents rounded/translucent source pixels from
                    // overlapping the live target reveal.
                    return CropRenderElement::from_element(rounded, output_scale, clip)
                        .map(Into::into);
                }
                CropRenderElement::from_element(element, output_scale, clip).map(Into::into)
            }
            Self::Border {
                id,
                commit,
                geometry,
                logical_size,
                shape,
                radius,
                ring,
            } => {
                if !include_border {
                    return None;
                }
                let mut geometry = rescale_rect(*geometry, captured_scale, output_scale);
                geometry.loc += offset;
                let mut shape = *shape;
                shape.loc += logical_offset;
                let ring = ring.map(|(mut inner_shape, inner_radius)| {
                    inner_shape.loc += logical_offset;
                    (inner_shape, inner_radius)
                });
                let border_color = snapshot_border_color(border_color, compositor_alpha_scale);
                if let Some((inner_shape, inner_radius)) = ring
                    && radius.iter().any(|radius| *radius > 0.0)
                    && let (_, _, Some(shader)) = shaders(renderer)
                    && let Ok(inner) = smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        geometry.loc.to_f64(),
                        white,
                        None,
                        Some(Rectangle::from_size((1.0, 1.0).into())),
                        Some(*logical_size),
                        Kind::Unspecified,
                    )
                {
                    return Some(RoundedBorderRenderElement::new(
                        inner,
                        id.clone(),
                        *commit,
                        border_color,
                        geometry,
                        shape,
                        inner_shape,
                        *radius,
                        inner_radius,
                        output_scale,
                        shader,
                    ).into());
                }
                if ring.is_some() {
                    return None;
                }
                if radius.iter().any(|radius| *radius > 0.0)
                    && let (_, Some(shader), _) = shaders(renderer)
                    && let Ok(inner) = smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        geometry.loc.to_f64(),
                        white,
                        None,
                        Some(Rectangle::from_size((1.0, 1.0).into())),
                        Some(*logical_size),
                        Kind::Unspecified,
                    )
                {
                    return Some(RoundedColorRenderElement::new(
                        inner,
                        id.clone(),
                        *commit,
                        border_color,
                        shape,
                        *radius,
                        output_scale,
                        shader,
                    ).into());
                }
                Some(
                    SolidColorRenderElement::new(
                        id.clone(),
                        geometry,
                        *commit,
                        border_color,
                        Kind::Unspecified,
                    )
                    .into(),
                )
            }
            Self::Solid {
                id,
                commit,
                color,
                alpha,
                geometry,
                logical_size,
                rounding,
            } => {
                let mut geometry = rescale_rect(*geometry, captured_scale, output_scale);
                geometry.loc += offset;
                let rounding = rounding.map(|(mut shape, radius)| {
                    shape.loc += logical_offset;
                    (shape, radius)
                });
                if let Some((shape, radius)) = rounding
                    && let (_, Some(shader), _) = shaders(renderer)
                    && let Ok(inner) = smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        geometry.loc.to_f64(),
                        white,
                        None,
                        Some(Rectangle::from_size((1.0, 1.0).into())),
                        Some(*logical_size),
                        Kind::Unspecified,
                    )
                {
                    return Some(RoundedColorRenderElement::new(
                        inner,
                        id.clone(),
                        *commit,
                        *color * *alpha * compositor_alpha_scale,
                        shape,
                        radius,
                        output_scale,
                        shader,
                    ).into());
                }
                Some(
                    SolidColorRenderElement::new(
                        id.clone(),
                        geometry,
                        *commit,
                        *color * *alpha * compositor_alpha_scale,
                        Kind::Unspecified,
                    )
                    .into(),
                )
            }
        }
    }
}

#[cfg(test)]
mod lineage_tests {
    use smithay::backend::renderer::Color32F;
    use smithay::utils::Point;

    use super::{CachedSnapshot, SceneSnapshotCache, SnapshotRefresh};
    use crate::{animation::TransitionId, desktop::ViewId, shell::SceneSnapshot};

    fn replacement_snapshot(
        view_id: ViewId,
        transition: TransitionId,
        source_transition: TransitionId,
    ) -> SceneSnapshot {
        SceneSnapshot {
            view_id,
            output_name: "B".to_owned(),
            source_output_name: "A".to_owned(),
            source_output_origin: Point::from((0, 0)),
            transition: Some(transition),
            source_transition: Some(source_transition),
            failure_group: None,
            translation: Point::from((0, 0)),
            clip: None,
            include_border: false,
            border_color: Color32F::BLACK,
            opacity: 1.0,
            special: false,
        }
    }

    #[test]
    fn replacement_resize_rekeys_its_exact_frozen_predecessor_before_retention() {
        let cache = SceneSnapshotCache::new();
        let view_id = ViewId::test(7);
        let predecessor = TransitionId::test(11);
        let replacement = TransitionId::test(12);
        cache.frozen.borrow_mut().insert(
            (predecessor, view_id, "A".to_owned()),
            CachedSnapshot {
                output_scale: Some(1.5),
                opacity: Some(0.75),
                ..CachedSnapshot::default()
            },
        );
        cache.snapshots.borrow_mut().insert(
            (view_id, "A".to_owned()),
            CachedSnapshot {
                output_scale: Some(2.0),
                opacity: Some(0.25),
                ..CachedSnapshot::default()
            },
        );

        cache.prepare_frozen(&replacement_snapshot(view_id, replacement, predecessor));
        cache.retain_frozen(&[replacement]);

        let frozen = cache.frozen.borrow();
        assert!(!frozen.contains_key(&(predecessor, view_id, "A".to_owned())));
        let inherited = frozen
            .get(&(replacement, view_id, "A".to_owned()))
            .expect("replacement source");
        assert_eq!(inherited.output_scale, Some(1.5));
        assert_eq!(inherited.opacity, Some(0.75));
    }

    #[test]
    fn replacement_resize_can_follow_an_unsubmitted_predecessor_to_retained_source() {
        let cache = SceneSnapshotCache::new();
        let view_id = ViewId::test(8);
        let retained_source = TransitionId::test(20);
        let unsubmitted_predecessor = TransitionId::test(21);
        let replacement = TransitionId::test(22);
        cache.frozen.borrow_mut().insert(
            (retained_source, view_id, "A".to_owned()),
            CachedSnapshot {
                output_scale: Some(1.0),
                opacity: Some(1.0),
                ..CachedSnapshot::default()
            },
        );

        cache.prepare_frozen(&replacement_snapshot(
            view_id,
            replacement,
            unsubmitted_predecessor,
        ));
        cache.retain_frozen(&[replacement]);

        assert!(
            cache
                .frozen
                .borrow()
                .contains_key(&(replacement, view_id, "A".to_owned()))
        );
    }

    #[test]
    fn invisible_owner_retention_preserves_source_during_another_active_resize() {
        let cache = SceneSnapshotCache::new();
        let view_id = ViewId::test(9);
        let key = (view_id, "DP-2".to_owned());
        cache.snapshots.borrow_mut().insert(
            key.clone(),
            CachedSnapshot {
                output_scale: Some(1.0),
                opacity: Some(1.0),
                ..CachedSnapshot::default()
            },
        );

        let mut refresh = SnapshotRefresh::new(true, "DP-2");
        refresh.retain(view_id);
        cache.finish_refresh(refresh);

        assert!(cache.snapshots.borrow().contains_key(&key));

        cache.finish_refresh(SnapshotRefresh::new(true, "DP-2"));
        assert!(!cache.snapshots.borrow().contains_key(&key));
    }
}

fn rescale_point(
    point: Point<f64, Physical>,
    source_scale: f64,
    destination_scale: f64,
) -> Point<f64, Physical> {
    Point::from((
        point.x / source_scale * destination_scale,
        point.y / source_scale * destination_scale,
    ))
}

fn rescale_rect(
    rectangle: Rectangle<i32, Physical>,
    source_scale: f64,
    destination_scale: f64,
) -> Rectangle<i32, Physical> {
    Rectangle::new(
        rescale_point(rectangle.loc.to_f64(), source_scale, destination_scale),
        Size::<f64, Physical>::from((
            f64::from(rectangle.size.w) / source_scale * destination_scale,
            f64::from(rectangle.size.h) / source_scale * destination_scale,
        )),
    )
    .to_i32_round()
}

fn compositor_alpha_scale(captured: f32, presented: f32) -> f32 {
    if captured > 0.0 {
        presented / captured
    } else {
        1.0
    }
}

fn snapshot_border_color(color: Color32F, compositor_alpha_scale: f32) -> Color32F {
    color * compositor_alpha_scale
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

#[cfg(test)]
mod tests {
    use smithay::backend::renderer::Color32F;
    use smithay::utils::{Physical, Point, Rectangle};

    use super::{compositor_alpha_scale, rescale_point, rescale_rect, snapshot_border_color};

    #[test]
    fn close_snapshot_replaces_captured_policy_alpha_once() {
        assert_eq!(compositor_alpha_scale(0.5, 0.5), 1.0);
        assert_eq!(0.4 * compositor_alpha_scale(0.5, 0.25), 0.2);
        assert_eq!(0.4 * compositor_alpha_scale(0.5, 1.0), 0.8);
        assert_eq!(compositor_alpha_scale(0.0, 0.0), 1.0);
    }

    #[test]
    fn cached_border_uses_the_same_close_multiplier_as_client_pixels() {
        let focused_border = Color32F::new(0.6, 0.3, 1.0, 0.8);
        let close_multiplier = compositor_alpha_scale(0.5, 0.125);

        assert_eq!(
            snapshot_border_color(focused_border, close_multiplier),
            Color32F::new(0.15, 0.075, 0.25, 0.2)
        );
    }

    #[test]
    fn snapshot_geometry_rescales_natural_pixels_across_fractional_outputs() {
        assert_eq!(
            rescale_point(Point::<f64, Physical>::from((150.0, -75.0)), 1.5, 1.0,),
            Point::from((100.0, -50.0))
        );
        assert_eq!(
            rescale_rect(
                Rectangle::<i32, Physical>::new((150, -75).into(), (300, 150).into()),
                1.5,
                1.0,
            ),
            Rectangle::new((100, -50).into(), (200, 100).into())
        );
    }
}
