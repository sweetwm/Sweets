use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Color32F, ContextId, Frame, Offscreen, Renderer,
            damage::OutputDamageTracker,
            element::surface::WaylandSurfaceRenderElement,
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
use super::{
    state::{SourceChange, SourceState, source_matches, update_source_state},
    stats::OptimizedBlurStats,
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
    requested_resource: Option<ResourceKey>,
    generation: usize,
    retry_generation: usize,
    source_state: Vec<SourceState>,
    clear: Option<[u32; 4]>,
    strength: Option<sweets_config::BlurStrength>,
    failure_generation: Option<usize>,
    stats: OptimizedBlurStats,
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

impl ResourceKey {
    fn matches(
        &self,
        output_name: &str,
        context: &ContextId<GlesTexture>,
        size: Size<i32, Buffer>,
        scale: f64,
        transform: Transform,
    ) -> bool {
        self.output_name == output_name
            && self.context == *context
            && self.size == size
            && self.scale_bits == scale.to_bits()
            && self.transform == transform
    }
}

impl OptimizedBlurCache {
    #[expect(
        clippy::too_many_arguments,
        reason = "one cached blur is keyed by its output, size, scale, transform, clear and strength"
    )]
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
        let context = renderer.context_id();
        let requested_resource_changed = self
            .requested_resource
            .as_ref()
            .is_none_or(|key| !key.matches(output_name, &context, size, scale, transform));
        if requested_resource_changed {
            self.requested_resource = Some(ResourceKey {
                output_name: output_name.to_owned(),
                context,
                size,
                scale_bits: scale.to_bits(),
                transform,
            });
        }
        let resource_changed =
            self.resources.as_ref().map(|value| &value.key) != self.requested_resource.as_ref();
        let source_change = update_source_state(&mut self.source_state, elements, scale);
        let source_changed = source_change != SourceChange::None;
        let clear = clear.map(f32::to_bits);
        let clear_changed = self.clear != Some(clear);
        let strength_changed = self.strength != Some(strength);
        if requested_resource_changed || source_changed || clear_changed || strength_changed {
            self.generation = self.generation.wrapping_add(1);
        }
        if requested_resource_changed
            || source_change == SourceChange::Topology
            || clear_changed
            || strength_changed
        {
            self.retry_generation = self.retry_generation.wrapping_add(1);
            self.failure_generation = None;
        }
        self.clear = Some(clear);
        self.strength = Some(strength);

        if self.failure_generation == Some(self.retry_generation) {
            return None;
        }
        let shaders = super::super::shaders::get(renderer)?;
        if resource_changed {
            let key = self
                .requested_resource
                .as_ref()
                .expect("a valid request has a resource key")
                .clone();
            if let Err(error) = self.replace_resources(renderer, &key, scale) {
                self.fail(output_name, &error, "allocation");
                return None;
            }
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
        self.prepared()
    }

    pub(crate) fn prepared_for(
        &self,
        elements: &[WaylandSurfaceRenderElement<GlesRenderer>],
        scale: f64,
        clear: [f32; 4],
        strength: sweets_config::BlurStrength,
    ) -> Option<PreparedOptimizedBlur> {
        (self.strength == Some(strength)
            && self.clear == Some(clear.map(f32::to_bits))
            && source_matches(&self.source_state, elements, scale))
        .then(|| self.prepared())
        .flatten()
    }

    /// Whether this cache holds nothing at all, so a reader building the first
    /// resource set replaces no description the display made
    pub(crate) fn is_empty(&self) -> bool {
        self.resources.is_none()
    }

    /// The prepared texture with no question asked about who is asking
    fn prepared(&self) -> Option<PreparedOptimizedBlur> {
        let resources = self.resources.as_ref()?;
        resources.ready.then(|| PreparedOptimizedBlur {
            texture: resources.blur[0].clone(),
            generation: self.generation,
            context: resources.key.context.clone(),
        })
    }

    /// Whether preparing for this geometry would replace a resource set this
    /// cache already holds for another. A cache holding nothing replaces
    /// nothing
    pub(crate) fn holds_other_resource(
        &self,
        renderer: &GlesRenderer,
        output_name: &str,
        size: Size<i32, Physical>,
        scale: f64,
        transform: Transform,
    ) -> bool {
        let size = Size::<i32, Buffer>::from((size.w, size.h));
        let context = renderer.context_id();
        self.requested_resource
            .as_ref()
            .is_some_and(|key| !key.matches(output_name, &context, size, scale, transform))
    }

    pub(crate) fn release(&mut self) {
        if self.resources.take().is_some() {
            self.stats.releases = self.stats.releases.saturating_add(1);
        }
        self.requested_resource = None;
        self.source_state = Vec::new();
        self.clear = None;
        self.strength = None;
        self.failure_generation = None;
    }

    pub(crate) fn note_occlusion_cull(&mut self) {
        self.stats.occlusion_culls = self.stats.occlusion_culls.saturating_add(1);
    }

    pub(crate) fn stats(&self) -> OptimizedBlurStats {
        self.stats
    }

    fn replace_resources(
        &mut self,
        renderer: &mut GlesRenderer,
        key: &ResourceKey,
        scale: f64,
    ) -> Result<(), CacheError> {
        let source = renderer.create_buffer(Fourcc::Abgr8888, key.size)?;
        let primary = renderer.create_buffer(Fourcc::Abgr8888, key.size)?;
        let scratch = renderer.create_buffer(Fourcc::Abgr8888, key.size)?;
        configure_clamp(renderer, &[&source, &primary, &scratch])?;
        let physical = Size::<i32, Physical>::from((key.size.w, key.size.h));
        if self.resources.take().is_some() {
            self.stats.releases = self.stats.releases.saturating_add(1);
        }
        self.resources = Some(Resources {
            key: key.clone(),
            source,
            blur: [primary, scratch],
            damage: OutputDamageTracker::new(physical, Scale::from(scale), Transform::Normal),
            ready: false,
        });
        self.stats.resource_sets = self.stats.resource_sets.saturating_add(1);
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
            self.stats.source_renders = self.stats.source_renders.saturating_add(1);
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
        self.stats.blur_renders = self.stats.blur_renders.saturating_add(1);
        Ok(())
    }

    fn fail(&mut self, output_name: &str, error: &CacheError, stage: &str) {
        if self.failure_generation != Some(self.retry_generation) {
            tracing::warn!(
                output = output_name,
                generation = self.generation,
                %error,
                stage,
                "disabled optimized blur on one output until its source topology, visual, or renderer state changes"
            );
            self.stats.failures = self.stats.failures.saturating_add(1);
        }
        self.failure_generation = Some(self.retry_generation);
        if let Some(resources) = &mut self.resources {
            resources.ready = false;
        }
    }
}
