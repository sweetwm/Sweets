use smithay::backend::renderer::gles::{GlesRenderer, GlesTexProgram, UniformName, UniformType};

#[derive(Clone, Debug)]
pub(super) struct BlurShaders {
    pub(super) down: GlesTexProgram,
    pub(super) up: GlesTexProgram,
    pub(super) finish: GlesTexProgram,
}

struct CachedBlurShaders(Option<BlurShaders>);

pub(super) fn get(renderer: &mut GlesRenderer) -> Option<BlurShaders> {
    if let Some(cached) = renderer
        .egl_context()
        .user_data()
        .get::<CachedBlurShaders>()
    {
        return cached.0.clone();
    }
    let compiled = compile(renderer)
        .map_err(|error| tracing::warn!(%error, "disabled scene blur for this renderer context after shader compilation failed"))
        .ok();
    renderer
        .egl_context()
        .user_data()
        .insert_if_missing(|| CachedBlurShaders(compiled));
    renderer
        .egl_context()
        .user_data()
        .get::<CachedBlurShaders>()
        .and_then(|cached| cached.0.clone())
}

fn compile(
    renderer: &mut GlesRenderer,
) -> Result<BlurShaders, smithay::backend::renderer::gles::GlesError> {
    let pass_uniforms = [
        UniformName::new("half_pixel", UniformType::_2f),
        UniformName::new("offset", UniformType::_1f),
        UniformName::new("sample_bounds", UniformType::_4f),
    ];
    let down = renderer
        .compile_custom_texture_shader(include_str!("blur_downsample.frag"), &pass_uniforms)?;
    let up = renderer
        .compile_custom_texture_shader(include_str!("blur_upsample.frag"), &pass_uniforms)?;
    let finish = renderer.compile_custom_texture_shader(
        concat!(
            include_str!("blur_finish.frag"),
            include_str!("../rounding_alpha.frag")
        ),
        &[
            UniformName::new("element_size", UniformType::_2f),
            UniformName::new("shape_offset", UniformType::_2f),
            UniformName::new("shape_size", UniformType::_2f),
            UniformName::new("corner_radius", UniformType::_4f),
            UniformName::new("clip_offset", UniformType::_2f),
            UniformName::new("clip_size", UniformType::_2f),
            UniformName::new("clip_radius", UniformType::_4f),
            UniformName::new("sweets_scale", UniformType::_1f),
            UniformName::new("noise", UniformType::_1f),
        ],
    )?;
    Ok(BlurShaders { down, up, finish })
}
