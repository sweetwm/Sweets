//! user GLSL that draws a window while it opens, see `plan/SHADER-ANIMATIONS.md`

use std::{cell::RefCell, fmt};

use smithay::{
    backend::renderer::{
        Texture,
        element::{
            Kind,
            texture::{TextureBuffer, TextureRenderElement},
            utils::CropRenderElement,
        },
        gles::{
            GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType,
            element::TextureShaderElement,
        },
    },
    utils::{Logical, Physical, Rectangle, Size, Transform},
};

use super::{
    SceneOutput, SceneRenderElement, geometry::physical_rect_from_rounded_edges,
    resize::texture_crop,
};

const PRELUDE: &str = include_str!("prelude.frag");
const EPILOGUE: &str = include_str!("epilogue.frag");

/// how far the draw area reaches past each side of the window, as a share of its size
const AREA_MARGIN: f64 = 0.25;

/// the programs one renderer draws with; replaced whole on install
#[derive(Default)]
struct InstalledShaders(RefCell<CompiledAnimationShaders>);

/// programs compiled for one renderer and not yet installed
#[derive(Clone, Default)]
pub(crate) struct CompiledAnimationShaders {
    window_open: Option<GlesTexProgram>,
    window_close: Option<GlesTexProgram>,
}

#[derive(Debug)]
pub(crate) struct AnimationShaderError {
    pub(crate) family: &'static str,
    pub(crate) renderer: String,
    pub(crate) path: std::path::PathBuf,
}

impl fmt::Display for AnimationShaderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the {} shader did not compile on {}; the GL error is in the session log",
            self.family, self.renderer
        )
    }
}

impl std::error::Error for AnimationShaderError {}

/// compiles every configured shader for one renderer, installing nothing. A
/// family the reload leaves as it was in `accepted` cannot reject it, so its
/// failure is returned beside the programs
pub(crate) fn compile(
    renderer: &mut GlesRenderer,
    shaders: &sweets_config::AnimationShaders,
    accepted: &sweets_config::AnimationShaders,
    renderer_name: &str,
) -> Result<(CompiledAnimationShaders, Vec<AnimationShaderError>), AnimationShaderError> {
    let mut failures = Vec::new();
    let mut family =
        |shader, accepted, name| match compile_family(renderer, shader, name, renderer_name) {
            Err(error) if shader == accepted => {
                failures.push(error);
                Ok(None)
            }
            outcome => outcome,
        };
    let compiled = CompiledAnimationShaders {
        window_open: family(shaders.window_open(), accepted.window_open(), "window_open")?,
        window_close: family(
            shaders.window_close(),
            accepted.window_close(),
            "window_close",
        )?,
    };
    Ok((compiled, failures))
}

/// compiles each family on its own, so one that fails draws a fade and the
/// other keeps its shader
pub(crate) fn compile_best_effort(
    renderer: &mut GlesRenderer,
    shaders: &sweets_config::AnimationShaders,
    renderer_name: &str,
) -> (CompiledAnimationShaders, Vec<AnimationShaderError>) {
    let mut failures = Vec::new();
    let mut family = |shader, name| {
        compile_family(renderer, shader, name, renderer_name).unwrap_or_else(|error| {
            failures.push(error);
            None
        })
    };
    let compiled = CompiledAnimationShaders {
        window_open: family(shaders.window_open(), "window_open"),
        window_close: family(shaders.window_close(), "window_close"),
    };
    (compiled, failures)
}

fn compile_family(
    renderer: &mut GlesRenderer,
    shader: Option<&sweets_config::AnimationShader>,
    family: &'static str,
    renderer_name: &str,
) -> Result<Option<GlesTexProgram>, AnimationShaderError> {
    let Some(shader) = shader else {
        return Ok(None);
    };
    let started = std::time::Instant::now();
    let program = compile_one(renderer, shader.source()).map_err(|error| {
        tracing::warn!(
            family,
            renderer = renderer_name,
            path = %shader.path().display(),
            %error,
            "animation shader did not compile"
        );
        AnimationShaderError {
            family,
            renderer: renderer_name.to_owned(),
            path: shader.path().to_path_buf(),
        }
    })?;
    tracing::debug!(
        family,
        renderer = renderer_name,
        elapsed_us = started.elapsed().as_micros(),
        "compiled animation shader"
    );
    Ok(Some(program))
}

fn compile_one(
    renderer: &mut GlesRenderer,
    source: &str,
) -> Result<GlesTexProgram, smithay::backend::renderer::gles::GlesError> {
    let mut text = String::with_capacity(PRELUDE.len() + source.len() + EPILOGUE.len() + 1);
    text.push_str(PRELUDE);
    text.push_str(source);
    text.push('\n');
    text.push_str(EPILOGUE);
    renderer.compile_custom_texture_shader(
        text,
        &[
            UniformName::new("sweets_area_to_window", UniformType::_4f),
            UniformName::new("sweets_window_to_texture", UniformType::_4f),
            UniformName::new("sweets_visibility", UniformType::_1f),
            UniformName::new("sweets_direction", UniformType::_1f),
            UniformName::new("sweets_size", UniformType::_2f),
            UniformName::new("sweets_scale", UniformType::_1f),
            UniformName::new("sweets_seed", UniformType::_1f),
        ],
    )
}

/// replaces the programs this renderer draws with; the old ones are freed
/// through Smithay's cleanup queue once no element holds them
pub(crate) fn install(renderer: &GlesRenderer, compiled: CompiledAnimationShaders) {
    let user_data = renderer.egl_context().user_data();
    user_data.insert_if_missing(InstalledShaders::default);
    if let Some(installed) = user_data.get::<InstalledShaders>() {
        *installed.0.borrow_mut() = compiled;
    }
}

pub(super) fn window_open_program(renderer: &GlesRenderer) -> Option<GlesTexProgram> {
    renderer
        .egl_context()
        .user_data()
        .get::<InstalledShaders>()
        .and_then(|installed| installed.0.borrow().window_open.clone())
}

pub(super) fn window_close_program(renderer: &GlesRenderer) -> Option<GlesTexProgram> {
    renderer
        .egl_context()
        .user_data()
        .get::<InstalledShaders>()
        .and_then(|installed| installed.0.borrow().window_close.clone())
}

/// one frame of a shader transition
pub(super) struct ShaderFrame {
    pub(super) program: GlesTexProgram,
    pub(super) texture: GlesTexture,
    /// what `texture` covers: the window and its shadow
    pub(super) texture_bounds: Rectangle<i32, Physical>,
    pub(super) window: Rectangle<i32, Logical>,
    pub(super) visibility: f32,
    pub(super) direction: f32,
    pub(super) seed: f32,
    pub(super) clip: Option<Rectangle<i32, Logical>>,
}

pub(super) fn element(
    renderer: &mut GlesRenderer,
    frame: ShaderFrame,
    output: SceneOutput<'_>,
) -> Option<SceneRenderElement> {
    let window = frame.window;
    if window.size.w <= 0 || window.size.h <= 0 {
        return None;
    }
    let margin_w = (f64::from(window.size.w) * AREA_MARGIN).ceil() as i32;
    let margin_h = (f64::from(window.size.h) * AREA_MARGIN).ceil() as i32;
    let bounds = frame.texture_bounds;
    if bounds.size.w <= 0 || bounds.size.h <= 0 {
        return None;
    }
    let mut draw_bounds = bounds.to_f64().to_logical(output.scale).to_i32_up();
    draw_bounds.loc += output.geometry.loc;
    let area = Rectangle::new(
        (window.loc.x - margin_w, window.loc.y - margin_h).into(),
        (window.size.w + 2 * margin_w, window.size.h + 2 * margin_h).into(),
    )
    .merge(draw_bounds);
    let crop = texture_crop(area, frame.clip, output)?;
    let physical = physical_rect_from_rounded_edges(area, output.geometry, output.scale);
    let texture_size = frame.texture.size();
    let buffer = TextureBuffer::from_texture(renderer, frame.texture, 1, Transform::Normal, None);
    let inner = TextureRenderElement::from_texture_buffer(
        (area.loc - output.geometry.loc)
            .to_f64()
            .to_physical(output.scale),
        &buffer,
        Some(1.0),
        Some(Rectangle::from_size(Size::<f64, Logical>::from((
            f64::from(texture_size.w),
            f64::from(texture_size.h),
        )))),
        Some(area.size),
        Kind::Unspecified,
    );
    let window_pixels = physical_rect_from_rounded_edges(window, output.geometry, output.scale);
    let width = f64::from(window_pixels.size.w);
    let height = f64::from(window_pixels.size.h);
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let uniforms = vec![
        Uniform::new(
            "sweets_area_to_window",
            [
                (f64::from(physical.size.w) / width) as f32,
                (f64::from(physical.size.h) / height) as f32,
                (f64::from(physical.loc.x - window_pixels.loc.x) / width) as f32,
                (f64::from(physical.loc.y - window_pixels.loc.y) / height) as f32,
            ],
        ),
        Uniform::new(
            "sweets_window_to_texture",
            [
                (width / f64::from(bounds.size.w)) as f32,
                (height / f64::from(bounds.size.h)) as f32,
                (f64::from(window_pixels.loc.x - bounds.loc.x) / f64::from(bounds.size.w)) as f32,
                (f64::from(window_pixels.loc.y - bounds.loc.y) / f64::from(bounds.size.h)) as f32,
            ],
        ),
        Uniform::new("sweets_visibility", frame.visibility.clamp(0.0, 1.0)),
        Uniform::new("sweets_direction", frame.direction),
        Uniform::new("sweets_size", [window.size.w as f32, window.size.h as f32]),
        Uniform::new("sweets_scale", output.scale as f32),
        Uniform::new("sweets_seed", frame.seed),
    ];
    let element = TextureShaderElement::new(inner, frame.program, uniforms);
    CropRenderElement::from_element(element, output.scale, crop).map(Into::into)
}

/// a stable value in `0..1` for one window, so its open and close share their noise
pub(super) fn seed(view: u64) -> f32 {
    let mut value = view ^ 0x9e37_79b9_7f4a_7c15;
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^= value >> 31;
    (value >> 40) as f32 / (1u64 << 24) as f32
}
