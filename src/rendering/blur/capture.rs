use smithay::{
    backend::renderer::{
        Bind, BlitFrame, Color32F, Frame, FrameContext, Renderer, Texture, TextureFilter,
        gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture, Uniform},
    },
    utils::{Buffer, Physical, Rectangle, Size, Transform},
};

use super::{parameters::BlurParameters, shaders::BlurShaders};

pub(super) fn capture_and_blur(
    frame: &mut GlesFrame<'_, '_>,
    src: Rectangle<f64, Buffer>,
    dst: Rectangle<i32, Physical>,
    textures: &mut [GlesTexture; 2],
    shaders: &BlurShaders,
    parameters: BlurParameters,
) -> Result<(), GlesError> {
    capture_active_framebuffer(frame, src, dst, textures)?;
    let mut renderer = frame.renderer();
    render_passes(renderer.as_mut(), textures, shaders, parameters)
}

fn capture_active_framebuffer(
    frame: &mut GlesFrame<'_, '_>,
    src: Rectangle<f64, Buffer>,
    dst: Rectangle<i32, Physical>,
    textures: &mut [GlesTexture; 2],
) -> Result<(), GlesError> {
    let transform = frame.transformation();
    let framebuffer_size = frame.output_size();
    let texture_size = textures[0].size();
    let target_size = texture_size.to_logical(1, Transform::Normal).to_physical(1);
    let mut renderer = frame.renderer();
    let mut target = renderer.as_mut().bind(&mut textures[0])?;
    let clear_sync = {
        let mut subframe = renderer
            .as_mut()
            .render(&mut target, target_size, Transform::Normal)?;
        subframe.clear(Color32F::TRANSPARENT, &[Rectangle::from_size(target_size)])?;
        subframe.finish()?
    };
    drop(renderer);
    frame.wait(&clear_sync)?;

    if transform == Transform::Normal {
        let sync = frame.blit_to(
            &mut target,
            dst,
            Rectangle::from_size(target_size),
            TextureFilter::Linear,
        )?;
        drop(target);
        return frame.wait(&sync);
    }

    drop(target);
    capture_transformed(frame, src, dst, framebuffer_size, textures)
}

fn capture_transformed(
    frame: &mut GlesFrame<'_, '_>,
    src: Rectangle<f64, Buffer>,
    dst: Rectangle<i32, Physical>,
    framebuffer_size: Size<i32, Physical>,
    textures: &mut [GlesTexture; 2],
) -> Result<(), GlesError> {
    let transform = frame.transformation();
    let transformed = transform.transform_rect_in(dst, &framebuffer_size);
    let mut renderer = frame.renderer();
    let mut scratch = renderer.as_mut().bind(&mut textures[1])?;
    drop(renderer);
    let sync = frame.blit_to(
        &mut scratch,
        transformed,
        Rectangle::from_size(transformed.size),
        TextureFilter::Linear,
    )?;
    drop(scratch);

    let texture_size = textures[0].size();
    let target_size = texture_size.to_logical(1, Transform::Normal).to_physical(1);
    let (target_texture, source_texture) = textures.split_at_mut(1);
    let mut renderer = frame.renderer();
    let mut target = renderer.as_mut().bind(&mut target_texture[0])?;
    let mut subframe = renderer
        .as_mut()
        .render(&mut target, target_size, Transform::Normal)?;
    subframe.wait(&sync)?;
    subframe.render_texture_from_to(
        &source_texture[0],
        Rectangle::from_size(Size::<f64, Buffer>::from((
            f64::from(transformed.size.w),
            f64::from(transformed.size.h),
        ))),
        src.to_logical(1.0, Transform::Normal, &Size::default())
            .to_physical(1.0)
            .to_i32_round(),
        &[Rectangle::from_size(dst.size)],
        &[Rectangle::from_size(dst.size)],
        transform.invert(),
        1.0,
        None,
        &[],
    )?;
    subframe
        .finish()
        .and_then(|sync| renderer.as_mut().wait(&sync))
}

pub(super) fn render_passes(
    renderer: &mut GlesRenderer,
    textures: &mut [GlesTexture; 2],
    shaders: &BlurShaders,
    parameters: BlurParameters,
) -> Result<(), GlesError> {
    let passes = usize::from(parameters.passes);
    for pass in 0..passes {
        render_pass(
            renderer,
            textures,
            pass % 2,
            1 << pass,
            1 << (pass + 1),
            &shaders.down,
            parameters.offset / (1 << pass) as f32,
        )?;
    }
    for pass in 0..passes {
        let source = (passes + pass) % 2;
        let source_divisor = 1 << (passes - pass);
        let target_divisor = 1 << (passes - pass - 1);
        render_pass(
            renderer,
            textures,
            source,
            source_divisor,
            target_divisor,
            &shaders.up,
            parameters.offset / source_divisor as f32,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn render_pass(
    renderer: &mut GlesRenderer,
    textures: &mut [GlesTexture; 2],
    source_index: usize,
    source_divisor: i32,
    target_divisor: i32,
    program: &smithay::backend::renderer::gles::GlesTexProgram,
    offset: f32,
) -> Result<(), GlesError> {
    let (source, target) = texture_pair(textures, source_index);
    let full_size = source.size();
    let source_size = downscaled(full_size, source_divisor);
    let target_size = downscaled(full_size, target_divisor);
    let framebuffer_size = full_size.to_logical(1, Transform::Normal).to_physical(1);
    let mut target_framebuffer = renderer.bind(target)?;
    let mut frame =
        renderer.render(&mut target_framebuffer, framebuffer_size, Transform::Normal)?;
    frame.clear(
        Color32F::TRANSPARENT,
        &[Rectangle::from_size(framebuffer_size)],
    )?;
    let half_pixel = (
        0.5 / source_size.w.max(1) as f32,
        0.5 / source_size.h.max(1) as f32,
    );
    let target_size = Size::<i32, Physical>::from((target_size.w, target_size.h));
    frame.render_texture_from_to(
        source,
        Rectangle::from_size(source_size.to_f64()),
        Rectangle::from_size(target_size),
        &[Rectangle::from_size(target_size)],
        &[Rectangle::from_size(target_size)],
        Transform::Normal,
        1.0,
        Some(program),
        &[
            Uniform::new("half_pixel", half_pixel),
            Uniform::new("offset", offset),
        ],
    )?;
    let sync = frame.finish()?;
    drop(target_framebuffer);
    renderer.wait(&sync)
}

fn texture_pair(
    textures: &mut [GlesTexture; 2],
    source_index: usize,
) -> (&GlesTexture, &mut GlesTexture) {
    if source_index == 0 {
        let (source, target) = textures.split_at_mut(1);
        (&source[0], &mut target[0])
    } else {
        let (target, source) = textures.split_at_mut(1);
        (&source[0], &mut target[0])
    }
}

fn downscaled(size: Size<i32, Buffer>, divisor: i32) -> Size<i32, Buffer> {
    Size::from(((size.w / divisor).max(1), (size.h / divisor).max(1)))
}
