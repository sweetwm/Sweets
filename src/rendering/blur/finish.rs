use smithay::{
    backend::renderer::{
        Texture,
        gles::{GlesError, GlesFrame, GlesTexProgram, GlesTexture, Uniform},
    },
    utils::{Buffer, Physical, Rectangle, Transform},
};

use super::{
    alpha_mask::{PreparedAlphaMask, bind_texture},
    geometry::{BlurClip, BlurGeometry},
    shaders::{FinishSourceMapping, finish_uniforms},
};

pub(super) struct BlurFinishDraw<'a> {
    pub(super) geometry: &'a BlurGeometry,
    pub(super) texture: &'a GlesTexture,
    pub(super) program: &'a GlesTexProgram,
    pub(super) alpha_mask: Option<&'a PreparedAlphaMask>,
    pub(super) finish: sweets_config::BlurFinish,
    pub(super) alpha: f32,
}

impl BlurFinishDraw<'_> {
    pub(super) fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        let Some(source) =
            FinishSourceMapping::for_draw(self.texture.size(), src, self.geometry.capture.size)
        else {
            return Ok(());
        };
        let clip = self.geometry.clip.unwrap_or(BlurClip {
            rect: Rectangle::from_size(self.geometry.capture.size),
            radius: [0.0; 4],
        });
        for mask in &self.geometry.masks {
            let mask_damage = damage
                .iter()
                .filter_map(|damage| damage.intersection(*mask))
                .collect::<Vec<_>>();
            if mask_damage.is_empty() {
                continue;
            }

            let mut uniforms = source.uniforms().to_vec();
            uniforms.extend([
                Uniform::new("shape_offset", (mask.loc.x as f32, mask.loc.y as f32)),
                Uniform::new("shape_size", (mask.size.w as f32, mask.size.h as f32)),
                Uniform::new(
                    "corner_radius",
                    self.geometry.drawing_radius(self.geometry.mask_radius),
                ),
                Uniform::new(
                    "clip_offset",
                    (clip.rect.loc.x as f32, clip.rect.loc.y as f32),
                ),
                Uniform::new(
                    "clip_size",
                    (clip.rect.size.w as f32, clip.rect.size.h as f32),
                ),
                Uniform::new("clip_radius", self.geometry.drawing_radius(clip.radius)),
                Uniform::new("sweets_scale", 1.0_f32),
                Uniform::new(
                    "foreground_border_alpha",
                    self.geometry.foreground_border_alpha,
                ),
            ]);
            uniforms.extend(PreparedAlphaMask::uniforms(self.alpha_mask));
            uniforms.extend(finish_uniforms(self.finish));
            frame.override_default_tex_program(self.program.clone(), uniforms);
            let result = self.draw_mask(frame, src, dst, &mask_damage, opaque_regions);
            frame.clear_tex_program_override();
            result?;
        }
        Ok(())
    }

    fn draw_mask(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        bind_texture(frame, self.alpha_mask)?;
        let result = frame.render_texture_from_to(
            self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            Transform::Normal,
            self.alpha,
            None,
            &[],
        );
        bind_texture(frame, None)?;
        result
    }
}
