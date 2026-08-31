use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Color32F, ContextId, Offscreen, Renderer,
            damage::OutputDamageTracker,
            element::{
                Element, Id, Kind,
                surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
            },
            gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture, ffi},
            utils::CommitCounter,
        },
    },
    utils::{Buffer, IsAlive, Logical, Physical, Point, Rectangle, Scale, Size, Transform},
};

use crate::shell::SceneBlur;

use super::{geometry::BlurGeometry, resources::configure_clamp};

#[derive(Clone, Debug)]
pub(super) struct PreparedAlphaMask {
    pub(super) texture: GlesTexture,
    pub(super) threshold: f32,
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

    pub(super) fn prepare(
        &mut self,
        renderer: &mut GlesRenderer,
        effect: &SceneBlur,
        geometry: &BlurGeometry,
        output: Rectangle<i32, Logical>,
        scale: f64,
    ) -> Option<PreparedAlphaMask> {
        let mask = effect.alpha_mask.as_ref()?;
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

        let location = mask.location - output.loc;
        let physical: Point<i32, Physical> = location.to_physical_precise_round(scale);
        let local = physical - geometry.capture.loc;
        let elements = if mask.surface.alive() {
            render_elements_from_surface_tree::<
                GlesRenderer,
                WaylandSurfaceRenderElement<GlesRenderer>,
            >(
                renderer,
                &mask.surface,
                local,
                scale,
                1.0,
                Kind::Unspecified,
            )
        } else {
            Vec::new()
        };
        if elements.is_empty()
            && let Some(resources) = self.entries[index].resources.as_ref()
        {
            return Some(PreparedAlphaMask {
                texture: resources.texture.clone(),
                threshold: mask.threshold.value(),
            });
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
            context: renderer.context_id(),
            size: Size::from((geometry.capture.size.w, geometry.capture.size.h)),
            scale_bits: scale.to_bits(),
        };
        let failure = FailureKey {
            resource: key.clone(),
            source,
            effect_commit: effect.commit,
        };
        if self.entries[index].failure.as_ref() == Some(&failure) {
            return None;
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
            return None;
        }
        self.entries[index].failure = None;
        let texture = self.entries[index].resources.as_ref()?.texture.clone();
        Some(PreparedAlphaMask {
            texture,
            threshold: mask.threshold.value(),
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
    });
    Ok(())
}

fn render_mask(
    renderer: &mut GlesRenderer,
    entry: &mut Entry,
    elements: &[WaylandSurfaceRenderElement<GlesRenderer>],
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

#[allow(unsafe_code)]
pub(super) fn bind_texture(
    frame: &mut GlesFrame<'_, '_>,
    mask: Option<&PreparedAlphaMask>,
) -> Result<(), GlesError> {
    frame.with_context(|gl| {
        // SAFETY: the mask belongs to this renderer context and is retained by
        // the render element. Unit zero is restored before Smithay draws.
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
