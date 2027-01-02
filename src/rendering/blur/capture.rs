use smithay::{
    backend::renderer::{
        Bind, BlitFrame, Color32F, Frame, FrameContext, Renderer, Texture, TextureFilter,
        gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture, Uniform, ffi},
    },
    utils::{Buffer, Physical, Rectangle, Size, Transform},
};

use super::{parameters::BlurParameters, resources::BlurTextures, shaders::BlurShaders};

pub(super) fn capture_and_blur(
    frame: &mut GlesFrame<'_, '_>,
    src: Rectangle<f64, Buffer>,
    dst: Rectangle<i32, Physical>,
    textures: &mut BlurTextures,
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
    textures: &mut BlurTextures,
) -> Result<(), GlesError> {
    let transform = frame.transformation();
    let framebuffer_size = frame.output_size();
    let images = &mut textures.images;
    let texture_size = images[0].size();
    let target_size = texture_size.to_logical(1, Transform::Normal).to_physical(1);
    // a copy from inside the framebuffer writes every texel, so it needs no clear
    if transform != Transform::Normal || !Rectangle::from_size(framebuffer_size).contains_rect(dst)
    {
        let mut renderer = frame.renderer();
        let mut target = renderer.as_mut().bind(&mut images[0])?;
        let mut subframe = renderer
            .as_mut()
            .render(&mut target, target_size, Transform::Normal)?;
        subframe.clear(Color32F::TRANSPARENT, &[Rectangle::from_size(target_size)])?;
        let sync = subframe.finish()?;
        drop(target);
        drop(renderer);
        frame.wait(&sync)?;
    }

    if transform == Transform::Normal {
        let mut target = frame.renderer().as_mut().bind(&mut images[0])?;
        let sync = frame.blit_to(
            &mut target,
            dst,
            Rectangle::from_size(target_size),
            TextureFilter::Linear,
        )?;
        drop(target);
        return frame.wait(&sync);
    }

    capture_transformed(frame, src, dst, framebuffer_size, images)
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
    textures: &mut BlurTextures,
    shaders: &BlurShaders,
    parameters: BlurParameters,
) -> Result<(), GlesError> {
    let BlurTextures { images, target } = textures;
    let size = images[0].size();
    let framebuffer_size = size.to_logical(1, Transform::Normal).to_physical(1);
    let mut target = renderer.bind(target)?;
    // one frame for all passes, because every finished frame submits its work to the GPU
    let mut frame = renderer.render(&mut target, framebuffer_size, Transform::Normal)?;
    let passes = usize::from(parameters.passes);
    for pass in 0..passes {
        render_pass(
            &mut frame,
            images,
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
            &mut frame,
            images,
            source,
            source_divisor,
            target_divisor,
            &shaders.up,
            parameters.offset / source_divisor as f32,
        )?;
    }
    let sync = frame.finish()?;
    drop(target);
    renderer.wait(&sync)
}

fn render_pass(
    frame: &mut GlesFrame<'_, '_>,
    images: &[GlesTexture; 2],
    source_index: usize,
    source_divisor: i32,
    target_divisor: i32,
    program: &smithay::backend::renderer::gles::GlesTexProgram,
    offset: f32,
) -> Result<(), GlesError> {
    let (source, target) = (&images[source_index], &images[1 - source_index]);
    let full_size = source.size();
    let source_size = downscaled(full_size, source_divisor);
    let target_size = downscaled(full_size, target_divisor);
    let framebuffer_size = full_size.to_logical(1, Transform::Normal).to_physical(1);
    attach(frame, target)?;
    frame.clear(
        Color32F::TRANSPARENT,
        &[Rectangle::from_size(framebuffer_size)],
    )?;
    let half_pixel = (
        0.5 / source_size.w.max(1) as f32,
        0.5 / source_size.h.max(1) as f32,
    );
    // reduced passes occupy only the allocation's top-left subrectangle, so
    // sampler edge clamping cannot protect their internal right/bottom edges.
    let sample_bounds = active_sample_bounds(full_size, source_size);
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
            Uniform::new("sample_bounds", sample_bounds),
        ],
    )
}

/// makes the frame draw into another texture of the same size
fn attach(frame: &mut GlesFrame<'_, '_>, texture: &GlesTexture) -> Result<(), GlesError> {
    frame.with_context(|gl| {
        // SAFETY: the frame keeps its context current and its framebuffer bound, and the
        // texture belongs to that context and outlives the frame.
        #[expect(
            unsafe_code,
            reason = "the GL attachment call is FFI; the invariant is stated above"
        )]
        unsafe {
            gl.FramebufferTexture2D(
                ffi::FRAMEBUFFER,
                ffi::COLOR_ATTACHMENT0,
                ffi::TEXTURE_2D,
                texture.tex_id(),
                0,
            );
        }
    })
}

fn downscaled(size: Size<i32, Buffer>, divisor: i32) -> Size<i32, Buffer> {
    Size::from(((size.w / divisor).max(1), (size.h / divisor).max(1)))
}

fn active_sample_bounds(full_size: Size<i32, Buffer>, active_size: Size<i32, Buffer>) -> [f32; 4] {
    let full_width = full_size.w.max(1) as f32;
    let full_height = full_size.h.max(1) as f32;
    let active_width = active_size.w.clamp(1, full_size.w.max(1)) as f32;
    let active_height = active_size.h.clamp(1, full_size.h.max(1)) as f32;
    [
        0.5 / full_width,
        0.5 / full_height,
        (active_width - 0.5) / full_width,
        (active_height - 0.5) / full_height,
    ]
}

#[cfg(test)]
mod tests {
    use smithay::{
        backend::{
            allocator::Fourcc,
            renderer::{
                Bind, Color32F, ExportMem, Frame, FrameContext, Offscreen, Renderer,
                gles::GlesTexture,
            },
        },
        utils::{Buffer, Physical, Rectangle, Size, Transform},
    };

    use super::{active_sample_bounds, downscaled};
    use crate::rendering::blur::{parameters::BlurParameters, resources::BlurTextures, shaders};

    /// every pass must fill the picture, and a window over the screen edge must not keep its last one
    #[test]
    fn reused_textures_hold_only_the_current_picture() {
        let _gpu = crate::rendering::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
            eprintln!("EGL surfaceless unavailable; blur capture skipped");
            return;
        };
        let size = Size::<i32, Buffer>::from((64, 64));
        let screen = Size::<i32, Physical>::from((64, 64));
        let shaders = shaders::get(&mut renderer).expect("blur shaders");
        let strength = sweets_config::BlurStrength::new(8).expect("blur strength");
        let parameters = BlurParameters::for_strength(strength);
        let mut textures = BlurTextures::new(&mut renderer, size).expect("blur textures");
        let mut screen_texture: GlesTexture = renderer
            .create_buffer(Fourcc::Abgr8888, size)
            .expect("screen texture");
        for (offset, blur) in [(0, true), (32, false)] {
            let mut target = renderer.bind(&mut screen_texture).expect("screen target");
            let mut frame = renderer
                .render(&mut target, screen, Transform::Normal)
                .expect("screen frame");
            let red = Color32F::new(1.0, 0.0, 0.0, 1.0);
            frame
                .clear(red, &[Rectangle::from_size(screen)])
                .expect("screen clear");
            let src = Rectangle::from_size(size.to_f64());
            let dst = Rectangle::new((offset, offset).into(), screen);
            super::capture_active_framebuffer(&mut frame, src, dst, &mut textures)
                .expect("scene capture");
            if blur {
                let mut guard = frame.renderer();
                super::render_passes(guard.as_mut(), &mut textures, &shaders, parameters)
                    .expect("blur passes");
            }
            let _ = frame.finish().expect("screen finish");
            drop(target);

            let result = renderer.bind(&mut textures.images[0]).expect("blur result");
            let mapping = renderer
                .copy_framebuffer(&result, Rectangle::from_size(size), Fourcc::Abgr8888)
                .expect("blur readback");
            let pixels = renderer.map_texture(&mapping).expect("blur pixels");
            for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let inside = index % 64 < 64 - offset as usize && index / 64 < 64 - offset as usize;
                let expected = if inside { [255, 0, 0, 255] } else { [0; 4] };
                assert_eq!(*pixel, expected, "offset {offset}, texel {index}");
            }
        }
    }

    #[test]
    fn reduced_pass_bounds_end_at_active_texel_centers() {
        let full = Size::<i32, Buffer>::from((3839, 2159));

        for divisor in [1, 2, 4, 8, 16] {
            let active = downscaled(full, divisor);
            let bounds = active_sample_bounds(full, active);

            assert_eq!(bounds[0], 0.5 / full.w as f32);
            assert_eq!(bounds[1], 0.5 / full.h as f32);
            assert_eq!(bounds[2], (active.w as f32 - 0.5) / full.w as f32);
            assert_eq!(bounds[3], (active.h as f32 - 0.5) / full.h as f32);
            assert!(bounds[2] < active.w as f32 / full.w as f32);
            assert!(bounds[3] < active.h as f32 / full.h as f32);
        }
    }
}
