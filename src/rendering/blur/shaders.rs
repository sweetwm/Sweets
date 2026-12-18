use smithay::{
    backend::renderer::gles::{GlesRenderer, GlesTexProgram, Uniform, UniformName, UniformType},
    utils::{Buffer, Physical, Rectangle, Size},
};

#[derive(Clone, Debug)]
pub(super) struct BlurShaders {
    pub(super) down: GlesTexProgram,
    pub(super) up: GlesTexProgram,
    pub(super) finish: GlesTexProgram,
}

struct CachedBlurShaders(Option<BlurShaders>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FinishSourceMapping {
    texture_size: (f32, f32),
    source_origin: (f32, f32),
    source_to_element_scale: (f32, f32),
}

impl FinishSourceMapping {
    pub(super) fn for_draw(
        texture_size: Size<i32, Buffer>,
        source: Rectangle<f64, Buffer>,
        element_size: Size<i32, Physical>,
    ) -> Option<Self> {
        if texture_size.w <= 0
            || texture_size.h <= 0
            || source.size.w <= 0.0
            || source.size.h <= 0.0
            || element_size.w <= 0
            || element_size.h <= 0
        {
            return None;
        }
        Some(Self {
            texture_size: (texture_size.w as f32, texture_size.h as f32),
            source_origin: (source.loc.x as f32, source.loc.y as f32),
            source_to_element_scale: (
                element_size.w as f32 / source.size.w as f32,
                element_size.h as f32 / source.size.h as f32,
            ),
        })
    }

    pub(super) fn uniforms(self) -> [Uniform<'static>; 3] {
        [
            Uniform::new("source_texture_size", self.texture_size),
            Uniform::new("source_origin", self.source_origin),
            Uniform::new("source_to_element_scale", self.source_to_element_scale),
        ]
    }
}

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
            UniformName::new("source_texture_size", UniformType::_2f),
            UniformName::new("source_origin", UniformType::_2f),
            UniformName::new("source_to_element_scale", UniformType::_2f),
            UniformName::new("shape_offset", UniformType::_2f),
            UniformName::new("shape_size", UniformType::_2f),
            UniformName::new("corner_radius", UniformType::_4f),
            UniformName::new("foreground_border_alpha", UniformType::_1f),
            UniformName::new("clip_offset", UniformType::_2f),
            UniformName::new("clip_size", UniformType::_2f),
            UniformName::new("clip_radius", UniformType::_4f),
            UniformName::new("sweets_scale", UniformType::_1f),
            UniformName::new("noise", UniformType::_1f),
            UniformName::new("saturation", UniformType::_1f),
            UniformName::new("brightness", UniformType::_1f),
            UniformName::new("contrast", UniformType::_1f),
            UniformName::new("color_enabled", UniformType::_1f),
            UniformName::new("alpha_mask", UniformType::_1i),
            UniformName::new("alpha_mask_enabled", UniformType::_1f),
            UniformName::new("alpha_mask_size", UniformType::_2f),
            UniformName::new("alpha_mask_mapping", UniformType::_3f),
            UniformName::new("blur_ignore_alpha", UniformType::_1f),
        ],
    )?;
    Ok(BlurShaders { down, up, finish })
}

/// the finish-pass uniforms that tint the blurred colour
pub(super) fn finish_uniforms(finish: sweets_config::BlurFinish) -> [Uniform<'static>; 5] {
    let color_enabled = if finish.is_neutral_color() {
        0.0_f32
    } else {
        1.0
    };
    [
        Uniform::new("noise", finish.noise().value()),
        Uniform::new("saturation", finish.saturation()),
        Uniform::new("brightness", finish.brightness()),
        Uniform::new("contrast", finish.contrast()),
        Uniform::new("color_enabled", color_enabled),
    ]
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Buffer, Physical, Rectangle, Size};

    use super::FinishSourceMapping;

    fn assert_local_point(
        mapping: FinishSourceMapping,
        texture_size: Size<i32, Buffer>,
        source_point: (f64, f64),
        expected: (f64, f64),
    ) {
        let uv = (
            source_point.0 / f64::from(texture_size.w),
            source_point.1 / f64::from(texture_size.h),
        );
        let actual = (
            (uv.0 * f64::from(mapping.texture_size.0) - f64::from(mapping.source_origin.0))
                * f64::from(mapping.source_to_element_scale.0),
            (uv.1 * f64::from(mapping.texture_size.1) - f64::from(mapping.source_origin.1))
                * f64::from(mapping.source_to_element_scale.1),
        );
        assert!((actual.0 - expected.0).abs() < 0.001, "{actual:?}");
        assert!((actual.1 - expected.1).abs() < 0.001, "{actual:?}");
    }

    #[test]
    fn finish_mapping_is_effect_local_for_every_output_crop_position() {
        let texture_size = Size::<i32, Buffer>::from((3840, 2160));
        let element_size = Size::<i32, Physical>::from((640, 360));
        for origin in [
            (0.0, 0.0),
            (120.0, 140.0),
            (1600.0, 900.0),
            (3200.0, 1800.0),
        ] {
            let source = Rectangle::new(origin.into(), (640.0, 360.0).into());
            let mapping = FinishSourceMapping::for_draw(texture_size, source, element_size)
                .expect("valid source mapping");
            for local in [(0.0, 0.0), (12.0, 12.0), (320.0, 180.0), (640.0, 360.0)] {
                assert_local_point(
                    mapping,
                    texture_size,
                    (origin.0 + local.0, origin.1 + local.1),
                    local,
                );
            }
        }
    }

    #[test]
    fn finish_mapping_preserves_scene_identity_and_scaled_crops() {
        let scene_size = Size::<i32, Buffer>::from((640, 360));
        let scene = FinishSourceMapping::for_draw(
            scene_size,
            Rectangle::from_size(Size::<f64, Buffer>::from((640.0, 360.0))),
            Size::<i32, Physical>::from((640, 360)),
        )
        .expect("valid scene mapping");
        assert_local_point(scene, scene_size, (127.0, 291.0), (127.0, 291.0));

        let scaled = FinishSourceMapping::for_draw(
            Size::<i32, Buffer>::from((1920, 1080)),
            Rectangle::new((300.0, 200.0).into(), (320.0, 180.0).into()),
            Size::<i32, Physical>::from((640, 360)),
        )
        .expect("valid scaled mapping");
        assert_local_point(
            scaled,
            Size::from((1920, 1080)),
            (460.0, 290.0),
            (320.0, 180.0),
        );
    }
}
