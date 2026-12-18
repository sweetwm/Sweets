use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Color32F, ContextId, Offscreen, Renderer, Texture,
            damage::OutputDamageTracker,
            element::{
                Element, Id, RenderElement,
                utils::{Relocate, RelocateRenderElement},
            },
            gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture, Uniform, ffi},
            utils::CommitCounter,
        },
    },
    utils::{Buffer, IsAlive, Logical, Physical, Point, Rectangle, Scale, Size, Transform},
};

use crate::shell::{SceneBlur, SceneBlurAlphaMask, SceneBlurAlphaSource};

use super::{geometry::BlurGeometry, resources::configure_clamp};

#[derive(Clone, Debug)]
pub(super) struct PreparedAlphaMask {
    texture: GlesTexture,
    threshold: f32,
    mapping: (f32, f32, f32),
}

#[derive(Clone)]
pub(in crate::rendering) struct RetainedAlphaMask {
    texture: GlesTexture,
    context: ContextId<GlesTexture>,
    origin: Point<f64, Logical>,
    scale: f64,
}

impl RetainedAlphaMask {
    pub(super) fn for_close(
        &self,
        renderer: &GlesRenderer,
        mask: &SceneBlurAlphaMask,
        geometry: &BlurGeometry,
        output: Rectangle<i32, Logical>,
        scale: f64,
    ) -> Option<PreparedAlphaMask> {
        let SceneBlurAlphaSource::Close { from, to } = mask.source else {
            return None;
        };
        if self.context != renderer.context_id() {
            return None;
        }
        let origin = |outer: crate::layout::LayoutRect| {
            ((Point::<i32, Logical>::from(outer.location) - output.loc).to_f64())
                .to_physical(scale)
                .to_i32_round()
        };
        // use the frozen layer's physical translation, independent of the current capture clip
        let offset = origin(to) - origin(from);
        let global =
            (geometry.capture.loc - offset).to_f64().to_logical(scale) + output.loc.to_f64();
        let shift = (global - self.origin).to_physical(self.scale);
        Some(PreparedAlphaMask {
            texture: self.texture.clone(),
            threshold: mask.threshold.value(),
            mapping: (shift.x as f32, shift.y as f32, (self.scale / scale) as f32),
        })
    }
}

impl PreparedAlphaMask {
    pub(super) fn uniforms(mask: Option<&Self>) -> [Uniform<'static>; 5] {
        let (size, threshold, mapping) = mask.map_or(((1.0, 1.0), 0.0, (0.0, 0.0, 1.0)), |mask| {
            let size = mask.texture.size();
            ((size.w as f32, size.h as f32), mask.threshold, mask.mapping)
        });
        [
            Uniform::new("alpha_mask", 1_i32),
            Uniform::new("alpha_mask_enabled", f32::from(u8::from(mask.is_some()))),
            Uniform::new("alpha_mask_size", size),
            Uniform::new("alpha_mask_mapping", mapping),
            Uniform::new("blur_ignore_alpha", threshold),
        ]
    }
}

/// what one frame of alpha-mask preparation produced for a blur effect
pub(super) enum AlphaMaskOutcome {
    Masked(PreparedAlphaMask),
    Unmasked,
    Failed,
}

#[derive(Debug, Default)]
pub(crate) struct AlphaMaskCache {
    entries: Vec<Entry>,
    frame: u64,
}

#[derive(Debug)]
struct Entry {
    id: Id,
    seen: u64,
    resources: Option<Resources>,
    failure: Option<FailureKey>,
}

#[derive(Debug)]
struct Resources {
    key: ResourceKey,
    texture: GlesTexture,
    damage: OutputDamageTracker,
    origin: Point<f64, Logical>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ResourceKey {
    context: ContextId<GlesTexture>,
    size: Size<i32, Buffer>,
    scale_bits: u64,
}

#[derive(Clone, Debug, PartialEq)]
struct SourceState {
    id: Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    alpha_bits: u32,
}

#[derive(Clone, Debug, PartialEq)]
struct FailureKey {
    resource: ResourceKey,
    source: Vec<SourceState>,
    effect_commit: CommitCounter,
}

#[derive(Debug)]
enum CacheError {
    Renderer(GlesError),
    Damage(smithay::backend::renderer::damage::Error<GlesError>),
    MissingResources,
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Renderer(error) => error.fmt(formatter),
            Self::Damage(error) => error.fmt(formatter),
            Self::MissingResources => formatter.write_str("alpha-mask resources are absent"),
        }
    }
}

impl From<GlesError> for CacheError {
    fn from(error: GlesError) -> Self {
        Self::Renderer(error)
    }
}

impl From<smithay::backend::renderer::damage::Error<GlesError>> for CacheError {
    fn from(error: smithay::backend::renderer::damage::Error<GlesError>) -> Self {
        Self::Damage(error)
    }
}

impl Entry {
    /// the retained mask texture, if it may still be bound in `context`
    fn reusable_mask(&mut self, context: &ContextId<GlesTexture>) -> Option<GlesTexture> {
        match self.resources.as_ref() {
            Some(resources) if resources.key.context == *context => Some(resources.texture.clone()),
            Some(_) => {
                self.resources = None;
                None
            }
            None => None,
        }
    }
}

impl AlphaMaskCache {
    pub(crate) fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    pub(crate) fn finish_frame(&mut self) {
        let frame = self.frame;
        self.entries.retain(|entry| entry.seen == frame);
    }

    pub(crate) fn release(&mut self) {
        self.entries.clear();
    }

    pub(in crate::rendering) fn retained(&self, id: &Id) -> Option<RetainedAlphaMask> {
        let resources = self
            .entries
            .iter()
            .find(|entry| &entry.id == id)?
            .resources
            .as_ref()?;
        Some(RetainedAlphaMask {
            texture: resources.texture.clone(),
            context: resources.key.context.clone(),
            origin: resources.origin,
            scale: f64::from_bits(resources.key.scale_bits),
        })
    }

    /// the outcome for a frame whose owner surface contributed no elements
    fn outcome_without_content(
        &mut self,
        index: usize,
        context: &ContextId<GlesTexture>,
        threshold: f32,
    ) -> AlphaMaskOutcome {
        match self.entries[index].reusable_mask(context) {
            Some(texture) => AlphaMaskOutcome::Masked(PreparedAlphaMask {
                texture,
                threshold,
                mapping: (0.0, 0.0, 1.0),
            }),
            None => AlphaMaskOutcome::Unmasked,
        }
    }

    pub(super) fn prepare(
        &mut self,
        renderer: &mut GlesRenderer,
        effect: &SceneBlur,
        geometry: &BlurGeometry,
        output: Rectangle<i32, Logical>,
        scale: f64,
    ) -> AlphaMaskOutcome {
        let Some(SceneBlurAlphaMask {
            source: SceneBlurAlphaSource::Live { surface, location },
            threshold,
            ..
        }) = effect.alpha_mask.as_ref()
        else {
            return AlphaMaskOutcome::Unmasked;
        };
        let index = self
            .entries
            .iter()
            .position(|entry| entry.id == effect.id)
            .unwrap_or_else(|| {
                self.entries.push(Entry {
                    id: effect.id.clone(),
                    seen: self.frame,
                    resources: None,
                    failure: None,
                });
                self.entries.len() - 1
            });
        self.entries[index].seen = self.frame;

        let context = renderer.context_id();
        let mut elements = Vec::new();
        if surface.alive() {
            super::super::surface_tree::render_elements(
                renderer,
                surface,
                *location - output.loc,
                scale,
                1.0,
                None,
                |_, _, _, element| {
                    // Translate after rounding on the output grid, even at a clipped edge.
                    elements.push(RelocateRenderElement::from_element(
                        element,
                        geometry.capture.loc.upscale(-1),
                        Relocate::Relative,
                    ));
                },
            );
        }
        if elements.is_empty() {
            return self.outcome_without_content(index, &context, threshold.value());
        }
        let source = elements
            .iter()
            .map(|element| SourceState {
                id: element.id().clone(),
                commit: element.current_commit(),
                geometry: element.geometry(Scale::from(scale)),
                alpha_bits: element.alpha().to_bits(),
            })
            .collect::<Vec<_>>();
        let key = ResourceKey {
            context,
            size: Size::from((geometry.capture.size.w, geometry.capture.size.h)),
            scale_bits: scale.to_bits(),
        };
        let failure = FailureKey {
            resource: key.clone(),
            source,
            effect_commit: effect.commit,
        };
        if self.entries[index].failure.as_ref() == Some(&failure) {
            return AlphaMaskOutcome::Failed;
        }

        let resource_changed = self.entries[index]
            .resources
            .as_ref()
            .is_none_or(|resources| resources.key != key);
        let result = if resource_changed {
            replace_resources(renderer, &mut self.entries[index], key, scale)
        } else {
            Ok(())
        }
        .and_then(|()| render_mask(renderer, &mut self.entries[index], &elements));
        if let Err(error) = result {
            tracing::warn!(
                output = effect.output_name,
                %error,
                "disabled one alpha-masked blur effect until its owner or renderer state changes"
            );
            self.entries[index].failure = Some(failure);
            return AlphaMaskOutcome::Failed;
        }
        self.entries[index].failure = None;
        let Some(resources) = self.entries[index].resources.as_mut() else {
            return AlphaMaskOutcome::Failed;
        };
        resources.origin = output.loc.to_f64() + geometry.capture.loc.to_f64().to_logical(scale);
        AlphaMaskOutcome::Masked(PreparedAlphaMask {
            texture: resources.texture.clone(),
            threshold: threshold.value(),
            mapping: (0.0, 0.0, 1.0),
        })
    }
}

fn replace_resources(
    renderer: &mut GlesRenderer,
    entry: &mut Entry,
    key: ResourceKey,
    scale: f64,
) -> Result<(), CacheError> {
    let texture = renderer.create_buffer(Fourcc::Abgr8888, key.size)?;
    configure_clamp(renderer, &[&texture])?;
    let physical = Size::<i32, Physical>::from((key.size.w, key.size.h));
    entry.resources = Some(Resources {
        key,
        texture,
        damage: OutputDamageTracker::new(physical, Scale::from(scale), Transform::Normal),
        origin: Point::default(),
    });
    Ok(())
}

fn render_mask(
    renderer: &mut GlesRenderer,
    entry: &mut Entry,
    elements: &[impl RenderElement<GlesRenderer>],
) -> Result<(), CacheError> {
    let resources = entry
        .resources
        .as_mut()
        .ok_or(CacheError::MissingResources)?;
    let mut target = renderer.bind(&mut resources.texture)?;
    let result = resources.damage.render_output(
        renderer,
        &mut target,
        1,
        elements,
        Color32F::TRANSPARENT,
    )?;
    renderer.wait(&result.sync)?;
    Ok(())
}

pub(super) fn bind_texture(
    frame: &mut GlesFrame<'_, '_>,
    mask: Option<&PreparedAlphaMask>,
) -> Result<(), GlesError> {
    frame.with_context(|gl| {
        // sAFETY: the mask belongs to this renderer context and is retained by
        // the render element. Unit zero is restored before Smithay draws
        #[expect(
            unsafe_code,
            reason = "the GL texture-unit binding calls are FFI; the invariant is stated above"
        )]
        unsafe {
            gl.ActiveTexture(ffi::TEXTURE1);
            gl.BindTexture(
                ffi::TEXTURE_2D,
                mask.map_or(0, |mask| mask.texture.tex_id()),
            );
            gl.ActiveTexture(ffi::TEXTURE0);
        }
    })
}

#[cfg(test)]
mod tests {
    use smithay::{
        backend::{
            allocator::Fourcc,
            renderer::element::Id,
            renderer::{
                ContextId, Offscreen, Renderer, damage::OutputDamageTracker, gles::GlesTexture,
            },
        },
        utils::{Physical, Scale, Size, Transform},
    };

    use super::{AlphaMaskCache, AlphaMaskOutcome, Entry, ResourceKey, Resources};

    fn cache_with(resources: Option<Resources>) -> AlphaMaskCache {
        AlphaMaskCache {
            entries: vec![Entry {
                id: Id::new(),
                seen: 0,
                resources,
                failure: None,
            }],
            frame: 0,
        }
    }

    /// an owner with no content and nothing to reuse must draw *unmasked*
    #[test]
    fn an_owner_without_content_or_a_retained_texture_draws_unmasked() {
        let mut cache = cache_with(None);
        assert!(matches!(
            cache.outcome_without_content(0, &ContextId::new(), 0.5),
            AlphaMaskOutcome::Unmasked
        ));
    }

    /// a retained mask survives a close, but only inside the context that
    /// created it: `GlesTexture` binds by GL name, so a superseded context
    /// would bind whatever now holds that name
    #[test]
    fn renderer_lab_retains_a_mask_only_inside_the_context_that_created_it() {
        let _gpu = crate::rendering::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
            eprintln!("EGL surfaceless rendering unavailable; alpha-mask retention lab skipped");
            return;
        };

        let context = renderer.context_id();
        let size = Size::from((8, 8));
        let texture: GlesTexture = renderer
            .create_buffer(Fourcc::Abgr8888, size)
            .expect("offscreen mask texture");
        let resources = |key_context| Resources {
            key: ResourceKey {
                context: key_context,
                size,
                scale_bits: 1.0_f64.to_bits(),
            },
            texture: texture.clone(),
            origin: Default::default(),
            damage: OutputDamageTracker::new(
                Size::<i32, Physical>::from((8, 8)),
                Scale::from(1.0),
                Transform::Normal,
            ),
        };

        let mut live = cache_with(Some(resources(context.clone())));
        let reused = match live.outcome_without_content(0, &context, 0.5) {
            AlphaMaskOutcome::Masked(mask) => mask,
            _ => panic!("a mask this context created is reusable"),
        };
        assert_eq!(reused.texture.tex_id(), texture.tex_id());
        assert!(live.entries[0].resources.is_some());

        let mut stale = cache_with(Some(resources(ContextId::new())));
        assert!(matches!(
            stale.outcome_without_content(0, &context, 0.5),
            AlphaMaskOutcome::Unmasked
        ));
        assert!(
            stale.entries[0].resources.is_none(),
            "a superseded context's texture can never be used again"
        );
    }
}
