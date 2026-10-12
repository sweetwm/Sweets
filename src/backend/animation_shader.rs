use smithay::backend::renderer::{ErasedContextId, Renderer, gles::GlesRenderer};

use super::Backend;
use crate::rendering::animation_shader::{self, AnimationShaderError, CompiledAnimationShaders};

/// shaders compiled on every live renderer, waiting for the rest of a reload
pub(crate) struct PreparedAnimationShaders {
    shaders: sweets_config::AnimationShaders,
    compiled: Vec<(ErasedContextId, CompiledAnimationShaders)>,
}

impl Backend {
    fn for_each_renderer(&mut self, mut visit: impl FnMut(&mut GlesRenderer, &str)) {
        match self {
            Self::Nested(backend) => visit(backend.renderer_mut(), "the nested renderer"),
            Self::Headless(backend) => visit(backend.renderer_mut(), "the headless renderer"),
            Self::Native(backend) => backend.for_each_renderer(visit),
        }
    }

    /// compiles on every renderer and installs nothing, so a failure leaves
    /// the running shaders untouched
    pub(crate) fn prepare_animation_shaders(
        &mut self,
        shaders: &sweets_config::AnimationShaders,
    ) -> Result<PreparedAnimationShaders, AnimationShaderError> {
        let mut compiled = Vec::new();
        let mut failure = None;
        self.for_each_renderer(|renderer, label| {
            if failure.is_some() {
                return;
            }
            match animation_shader::compile(renderer, shaders, label) {
                Ok(programs) => compiled.push((renderer.context_id().erased(), programs)),
                Err(error) => failure = Some(error),
            }
        });
        match failure {
            Some(error) => Err(error),
            None => Ok(PreparedAnimationShaders {
                shaders: shaders.clone(),
                compiled,
            }),
        }
    }

    pub(crate) fn install_animation_shaders(&mut self, prepared: PreparedAnimationShaders) {
        let PreparedAnimationShaders { shaders, compiled } = prepared;
        self.for_each_renderer(|renderer, _| {
            let context = renderer.context_id().erased();
            let programs = compiled
                .iter()
                .find(|(id, _)| *id == context)
                .map(|(_, programs)| programs.clone())
                .unwrap_or_default();
            animation_shader::install(renderer, programs);
        });
        if let Self::Native(backend) = self {
            backend.set_animation_shaders(&shaders);
        }
    }

    /// startup: each renderer compiles alone, and one that fails draws a fade
    pub(crate) fn install_animation_shaders_best_effort(
        &mut self,
        shaders: &sweets_config::AnimationShaders,
    ) -> Vec<AnimationShaderError> {
        let mut failures = Vec::new();
        self.for_each_renderer(|renderer, label| {
            match animation_shader::compile(renderer, shaders, label) {
                Ok(programs) => animation_shader::install(renderer, programs),
                Err(error) => {
                    animation_shader::install(renderer, CompiledAnimationShaders::default());
                    failures.push(error);
                }
            }
        });
        if let Self::Native(backend) = self {
            backend.set_animation_shaders(shaders);
        }
        failures
    }
}
