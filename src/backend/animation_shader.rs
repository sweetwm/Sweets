use smithay::backend::renderer::{ErasedContextId, Renderer, gles::GlesRenderer};

use super::Backend;
use crate::rendering::animation_shader::{self, AnimationShaderError, CompiledAnimationShaders};

/// shaders compiled on every live renderer, waiting for the rest of a reload
pub(crate) struct PreparedAnimationShaders {
    shaders: sweets_config::AnimationShaders,
    compiled: Vec<(ErasedContextId, CompiledAnimationShaders)>,
    failures: Vec<AnimationShaderError>,
}

impl Backend {
    fn for_each_renderer(&mut self, mut visit: impl FnMut(&mut GlesRenderer, &str)) {
        match self {
            Self::Nested(backend) => visit(backend.renderer_mut(), "the nested renderer"),
            Self::Headless(backend) => visit(backend.renderer_mut(), "the headless renderer"),
            Self::Native(backend) => backend.for_each_renderer(visit),
        }
    }

    /// compiles on every renderer and installs nothing, so a changed shader
    /// that fails leaves the running shaders untouched
    pub(crate) fn prepare_animation_shaders(
        &mut self,
        shaders: &sweets_config::AnimationShaders,
        accepted: &sweets_config::AnimationShaders,
    ) -> Result<PreparedAnimationShaders, AnimationShaderError> {
        let mut compiled = Vec::new();
        let mut failures = Vec::new();
        let mut failure = None;
        self.for_each_renderer(|renderer, label| {
            if failure.is_some() {
                return;
            }
            match animation_shader::compile(renderer, shaders, accepted, label) {
                Ok((programs, errors)) => {
                    compiled.push((renderer.context_id().erased(), programs));
                    failures.extend(errors);
                }
                Err(error) => failure = Some(error),
            }
        });
        match failure {
            Some(error) => Err(error),
            None => Ok(PreparedAnimationShaders {
                shaders: shaders.clone(),
                compiled,
                failures,
            }),
        }
    }

    /// returns the unchanged shaders that still do not compile
    pub(crate) fn install_animation_shaders(
        &mut self,
        prepared: PreparedAnimationShaders,
    ) -> Vec<AnimationShaderError> {
        let PreparedAnimationShaders {
            shaders,
            compiled,
            failures,
        } = prepared;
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
        failures
    }

    /// startup: each renderer compiles alone, and one that fails draws a fade
    pub(crate) fn install_animation_shaders_best_effort(
        &mut self,
        shaders: &sweets_config::AnimationShaders,
    ) -> Vec<AnimationShaderError> {
        let mut failures = Vec::new();
        self.for_each_renderer(|renderer, label| {
            let (programs, errors) =
                animation_shader::compile_best_effort(renderer, shaders, label);
            animation_shader::install(renderer, programs);
            failures.extend(errors);
        });
        if let Self::Native(backend) = self {
            backend.set_animation_shaders(shaders);
        }
        failures
    }
}
