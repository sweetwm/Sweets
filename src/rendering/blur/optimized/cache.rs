use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Color32F, ContextId, Frame, Offscreen, Renderer,
            damage::OutputDamageTracker,
            element::{Element, surface::WaylandSurfaceRenderElement},
            gles::{GlesError, GlesRenderer, GlesTexture},
        },
    },
    utils::{Buffer, Physical, Rectangle, Scale, Size, Transform},
};

#[derive(Debug)]
enum CacheError {
    Renderer(GlesError),
    Damage(smithay::backend::renderer::damage::Error<GlesError>),
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Renderer(error) => error.fmt(formatter),
            Self::Damage(error) => error.fmt(formatter),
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

use super::super::{
    capture::render_passes, parameters::BlurParameters, resources::configure_clamp,
    shaders::BlurShaders,
};

#[derive(Clone, Debug)]
pub(crate) struct PreparedOptimizedBlur {
    pub(super) texture: GlesTexture,
    pub(super) generation: usize,
    pub(super) context: ContextId<GlesTexture>,
}

#[derive(Debug, Default)]
pub(crate) struct OptimizedBlurCache {
    resources: Option<Resources>,
    generation: usize,
    source_state: Vec<SourceState>,
    clear: Option<[u32; 4]>,
    strength: Option<sweets_config::BlurStrength>,
    failure_generation: Option<usize>,
}

#[derive(Debug)]
struct Resources {
    key: ResourceKey,
    source: GlesTexture,
    blur: [GlesTexture; 2],
    damage: OutputDamageTracker,
    ready: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ResourceKey {
    output_name: String,
    context: ContextId<GlesTexture>,
    size: Size<i32, Buffer>,
    scale_bits: u64,
    transform: Transform,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SourceState {
    id: smithay::backend::renderer::element::Id,
    commit: smithay::backend::renderer::utils::CommitCounter,
    geometry: Rectangle<i32, Physical>,
    transform: Transform,
    alpha_bits: u32,
}

impl OptimizedBlurCache {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &mut self,
        renderer: &mut GlesRenderer,
        output_name: &str,
        size: Size<i32, Physical>,
        scale: f64,
        transform: Transform,
        clear: [f32; 4],
        strength: sweets_config::BlurStrength,
        elements: &[WaylandSurfaceRenderElement<GlesRenderer>],
    ) -> Option<PreparedOptimizedBlur> {
        let size = Size::<i32, Buffer>::from((size.w, size.h));
        if size.w <= 0 || size.h <= 0 {
            self.release();
            return None;
        }
        let key = ResourceKey {
            output_name: output_name.to_owned(),
            context: renderer.context_id(),
            size,
            scale_bits: scale.to_bits(),
            transform,
        };
        let state = source_state(elements, scale);
        let clear = clear.map(f32::to_bits);
        let resource_changed = self.resources.as_ref().map(|value| &value.key) != Some(&key);
        let source_changed = self.source_state != state;
        let clear_changed = self.clear != Some(clear);
        let strength_changed = self.strength != Some(strength);
        if resource_changed || source_changed || clear_changed || strength_changed {
            self.generation = self.generation.wrapping_add(1);
            self.failure_generation = None;
        }
        self.source_state = state;
        self.clear = Some(clear);
        self.strength = Some(strength);

        if self.failure_generation == Some(self.generation) {
            return None;
        }
        let shaders = super::super::shaders::get(renderer)?;
        if resource_changed && let Err(error) = self.replace_resources(renderer, key, scale) {
            self.fail(output_name, &error, "allocation");
            return None;
        }
        let source_dirty = resource_changed || source_changed || clear_changed;
        let source_rendered = if source_dirty {
            match self.render_source(renderer, clear.map(f32::from_bits), elements) {
                Ok(rendered) => rendered,
                Err(error) => {
                    self.fail(output_name, &error, "source-render");
                    return None;
                }
            }
        } else {
            false
        };
        let needs_blur = self
            .resources
            .as_ref()
            .is_some_and(|resources| !resources.ready)
            || source_rendered
            || strength_changed;
        if needs_blur && let Err(error) = self.render_blur(renderer, strength, &shaders) {
            self.fail(output_name, &error, "blur");
            return None;
        }
        let resources = self.resources.as_ref()?;
        resources.ready.then(|| PreparedOptimizedBlur {
            texture: resources.blur[0].clone(),
            generation: self.generation,
            context: resources.key.context.clone(),
        })
    }

    pub(crate) fn release(&mut self) {
        self.resources = None;
        self.source_state.clear();
        self.clear = None;
        self.strength = None;
        self.failure_generation = None;
    }

    fn replace_resources(
        &mut self,
        renderer: &mut GlesRenderer,
        key: ResourceKey,
        scale: f64,
    ) -> Result<(), CacheError> {
        let source = renderer.create_buffer(Fourcc::Abgr8888, key.size)?;
        let primary = renderer.create_buffer(Fourcc::Abgr8888, key.size)?;
        let scratch = renderer.create_buffer(Fourcc::Abgr8888, key.size)?;
        configure_clamp(renderer, &[&source, &primary, &scratch])?;
        let physical = Size::<i32, Physical>::from((key.size.w, key.size.h));
        self.resources = Some(Resources {
            key,
            source,
            blur: [primary, scratch],
            damage: OutputDamageTracker::new(physical, Scale::from(scale), Transform::Normal),
            ready: false,
        });
        Ok(())
    }

    fn render_source(
        &mut self,
        renderer: &mut GlesRenderer,
        clear: [f32; 4],
        elements: &[WaylandSurfaceRenderElement<GlesRenderer>],
    ) -> Result<bool, CacheError> {
        let resources = self.resources.as_mut().expect("resources are prepared");
        let mut target = renderer.bind(&mut resources.source)?;
        let result = resources.damage.render_output(
            renderer,
            &mut target,
            1,
            elements,
            Color32F::from(clear),
        )?;
        let rendered = result.damage.is_some();
        renderer.wait(&result.sync)?;
        if rendered {
            resources.ready = false;
        }
        Ok(rendered)
    }

    fn render_blur(
        &mut self,
        renderer: &mut GlesRenderer,
        strength: sweets_config::BlurStrength,
        shaders: &BlurShaders,
    ) -> Result<(), CacheError> {
        let resources = self.resources.as_mut().expect("resources are prepared");
        let physical = Size::<i32, Physical>::from((resources.key.size.w, resources.key.size.h));
        let mut target = renderer.bind(&mut resources.blur[0])?;
        let mut frame = renderer.render(&mut target, physical, Transform::Normal)?;
        frame.render_texture_from_to(
            &resources.source,
            Rectangle::from_size(resources.key.size.to_f64()),
            Rectangle::from_size(physical),
            &[Rectangle::from_size(physical)],
            &[Rectangle::from_size(physical)],
            Transform::Normal,
            1.0,
            None,
            &[],
        )?;
        let sync = frame.finish()?;
        drop(target);
        renderer.wait(&sync)?;
        render_passes(
            renderer,
            &mut resources.blur,
            shaders,
            BlurParameters::for_strength(strength),
        )?;
        resources.ready = true;
        Ok(())
    }

    fn fail(&mut self, output_name: &str, error: &CacheError, stage: &str) {
        if self.failure_generation != Some(self.generation) {
            tracing::warn!(
                output = output_name,
                generation = self.generation,
                %error,
                stage,
                "disabled optimized blur on one output until its source or renderer state changes"
            );
        }
        self.failure_generation = Some(self.generation);
        if let Some(resources) = &mut self.resources {
            resources.ready = false;
        }
    }
}

fn source_state(
    elements: &[WaylandSurfaceRenderElement<GlesRenderer>],
    scale: f64,
) -> Vec<SourceState> {
    let scale = Scale::from(scale);
    elements
        .iter()
        .map(|element| SourceState {
            id: element.id().clone(),
            commit: element.current_commit(),
            geometry: element.geometry(scale),
            transform: element.transform(),
            alpha_bits: element.alpha().to_bits(),
        })
        .collect()
}
