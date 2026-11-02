use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Color32F, ContextId, Frame, Offscreen, Renderer,
            damage::OutputDamageTracker,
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
    pub(crate) texture: GlesTexture,
    pub(crate) generation: usize,
    pub(crate) context: ContextId<GlesTexture>,
}

#[derive(Clone, Debug)]
pub(crate) struct PreparedBackdrop {
    pub(crate) source: PreparedOptimizedBlur,
    pub(crate) blur: Option<PreparedOptimizedBlur>,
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
    blur: Option<[GlesTexture; 2]>,
    source_ready: bool,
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
        strength: Option<sweets_config::BlurStrength>,
        elements: &[crate::rendering::background::BackdropElement],
    ) -> Option<PreparedBackdrop> {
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
        let strength_changed = self.strength != strength;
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
        self.strength = strength;

        if self.failure_generation == Some(self.retry_generation) {
            return None;
        }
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
        let source_dirty = resource_changed
            || source_changed
            || clear_changed
            || self
                .resources
                .as_ref()
                .is_some_and(|resources| !resources.source_ready);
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
        if let Some(strength) = strength {
            let shaders = super::super::shaders::get(renderer)?;
            if needs_blur && let Err(error) = self.render_blur(renderer, strength, &shaders) {
                self.fail(output_name, &error, "blur");
                return None;
            }
        } else if let Some(resources) = &mut self.resources {
            resources.blur = None;
            resources.ready = false;
        }
        self.prepared()
    }

    pub(crate) fn prepared_for(
        &self,
        elements: &[crate::rendering::background::BackdropElement],
        scale: f64,
        clear: [f32; 4],
        strength: Option<sweets_config::BlurStrength>,
    ) -> Option<PreparedBackdrop> {
        (self.strength == strength
            && self.clear == Some(clear.map(f32::to_bits))
            && source_matches(&self.source_state, elements, scale))
        .then(|| self.prepared())
        .flatten()
    }

    /// whether this cache holds nothing at all, so a reader building the first
    /// resource set replaces no description the display made
    pub(crate) fn is_empty(&self) -> bool {
        self.resources.is_none()
    }

    fn prepared(&self) -> Option<PreparedBackdrop> {
        let resources = self.resources.as_ref()?;
        resources.source_ready.then(|| PreparedBackdrop {
            source: PreparedOptimizedBlur {
                texture: resources.source.clone(),
                generation: self.generation,
                context: resources.key.context.clone(),
            },
            blur: resources
                .blur
                .as_ref()
                .filter(|_| resources.ready)
                .map(|blur| PreparedOptimizedBlur {
                    texture: blur[0].clone(),
                    generation: self.generation,
                    context: resources.key.context.clone(),
                }),
        })
    }

    /// whether preparing for this geometry would replace a resource set this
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
        configure_clamp(renderer, &[&source])?;
        let physical = Size::<i32, Physical>::from((key.size.w, key.size.h));
        if self.resources.take().is_some() {
            self.stats.releases = self.stats.releases.saturating_add(1);
        }
        self.resources = Some(Resources {
            key: key.clone(),
            source,
            blur: None,
            source_ready: false,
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
        elements: &[crate::rendering::background::BackdropElement],
    ) -> Result<bool, CacheError> {
        let resources = self.resources.as_mut().expect("resources are prepared");
        let mut target = renderer.bind(&mut resources.source)?;
        let result = resources.damage.render_output(
            renderer,
            &mut target,
            usize::from(resources.source_ready),
            elements,
            Color32F::from(clear),
        )?;
        let rendered = result.damage.is_some();
        renderer.wait(&result.sync)?;
        if rendered {
            resources.source_ready = true;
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
        if resources.blur.is_none() {
            let primary = renderer.create_buffer(Fourcc::Abgr8888, resources.key.size)?;
            let scratch = renderer.create_buffer(Fourcc::Abgr8888, resources.key.size)?;
            configure_clamp(renderer, &[&primary, &scratch])?;
            resources.blur = Some([primary, scratch]);
        }
        let blur = resources
            .blur
            .as_mut()
            .expect("blur textures were allocated above");
        let mut target = renderer.bind(&mut blur[0])?;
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
            blur,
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
            resources.source_ready = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_only_demand_never_allocates_or_runs_blur_and_can_upgrade_in_place() {
        let _guard = crate::rendering::RASTER_GPU.lock().expect("raster lock");
        let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
            return;
        };
        let mut cache = OptimizedBlurCache::default();
        let size = (64, 48).into();
        let clear = [0.2, 0.4, 0.6, 1.0];
        let source = cache
            .prepare(
                &mut renderer,
                "test",
                size,
                1.5,
                Transform::Normal,
                clear,
                None,
                &[],
            )
            .expect("source");
        assert!(source.blur.is_none());
        assert!(cache.resources.as_ref().expect("resources").blur.is_none());
        assert_eq!(cache.stats.source_renders, 1);
        assert_eq!(cache.stats.blur_renders, 0);
        cache
            .prepare(
                &mut renderer,
                "test",
                size,
                1.5,
                Transform::Normal,
                clear,
                None,
                &[],
            )
            .expect("reuse");
        assert_eq!(cache.stats.source_renders, 1);
        let strength = Some(sweets_config::BlurStrength::new(4).expect("strength"));
        assert!(
            cache
                .prepare(
                    &mut renderer,
                    "test",
                    size,
                    1.5,
                    Transform::Normal,
                    clear,
                    strength,
                    &[]
                )
                .expect("blur")
                .blur
                .is_some()
        );
        assert_eq!(cache.stats.resource_sets, 1);
        assert_eq!(cache.stats.source_renders, 1);
        assert_eq!(cache.stats.blur_renders, 1);
        cache
            .prepare(
                &mut renderer,
                "test",
                size,
                1.5,
                Transform::Normal,
                clear,
                None,
                &[],
            )
            .expect("source only");
        assert!(cache.resources.as_ref().expect("resources").blur.is_none());
        assert_eq!(cache.stats.source_renders, 1);
        assert!(
            cache
                .prepared_for(&[], 1.5, [0.9, 0.1, 0.2, 1.0], None)
                .is_none()
        );
        cache.release();
        assert!(cache.resources.is_none());
    }
}
