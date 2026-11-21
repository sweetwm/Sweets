use std::cell::RefCell;

use smithay::{
    backend::renderer::{
        FrameContext, Renderer, Texture,
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture, Uniform},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform, user_data::UserDataMap},
};

use crate::shell::SceneBlur;

use super::{
    alpha_mask::{PreparedAlphaMask, bind_texture},
    geometry::BlurGeometry,
    shaders::{BlurShaders, FinishSourceMapping, finish_uniforms},
};

mod cache;
mod state;
mod stats;

pub(crate) use cache::{OptimizedBlurCache, PreparedBackdrop, PreparedOptimizedBlur};
pub(crate) use stats::OptimizedBlurStats;

#[derive(Debug)]
pub(crate) struct OptimizedBlurRenderElement {
    id: Id,
    commit: CommitCounter,
    pub(super) geometry: BlurGeometry,
    finish: sweets_config::BlurFinish,
    alpha: f32,
    shaders: BlurShaders,
    texture: GlesTexture,
    context: smithay::backend::renderer::ContextId<GlesTexture>,
    output_name: String,
    alpha_mask: Option<PreparedAlphaMask>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct DrawFailure {
    context: smithay::backend::renderer::ContextId<GlesTexture>,
    commit: CommitCounter,
    destination: Rectangle<i32, Physical>,
}

impl OptimizedBlurRenderElement {
    pub(super) fn new(
        blur: &SceneBlur,
        geometry: BlurGeometry,
        shaders: BlurShaders,
        prepared: &PreparedOptimizedBlur,
        alpha_mask: Option<PreparedAlphaMask>,
    ) -> Self {
        let visual = blur
            .commit
            .distance(Some(CommitCounter::default()))
            .unwrap_or(usize::MAX);
        let commit = CommitCounter::from(prepared.generation.wrapping_mul(31).wrapping_add(visual));
        Self {
            id: blur.id.clone(),
            commit,
            geometry,
            finish: blur.finish,
            alpha: blur.alpha,
            shaders,
            texture: prepared.texture.clone(),
            context: prepared.context.clone(),
            output_name: blur.output_name.clone(),
            alpha_mask,
        }
    }

    fn local_damage(&self, damage: &[Rectangle<i32, Physical>]) -> Vec<Rectangle<i32, Physical>> {
        damage
            .iter()
            .filter_map(|damage| {
                damage.intersection(Rectangle::from_size(self.geometry.capture.size))
            })
            .collect()
    }
}

impl Element for OptimizedBlurRenderElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::new(
            Point::<f64, Buffer>::from((
                f64::from(self.geometry.capture.loc.x),
                f64::from(self.geometry.capture.loc.y),
            )),
            Size::<f64, Buffer>::from((
                f64::from(self.geometry.capture.size.w),
                f64::from(self.geometry.capture.size.h),
            )),
        )
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry.capture
    }

    fn transform(&self) -> Transform {
        Transform::Normal
    }

    fn damage_since(
        &self,
        _scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        if commit == Some(self.commit) {
            DamageSet::default()
        } else {
            DamageSet::from_slice(&[Rectangle::from_size(self.geometry.capture.size)])
        }
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::default()
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<GlesRenderer> for OptimizedBlurRenderElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let context_matches = {
            let renderer = frame.renderer();
            renderer.as_ref().context_id() == self.context
        };
        if !context_matches {
            return Ok(());
        }
        let failures =
            cache.map(|cache| cache.get_or_insert(RefCell::<Option<DrawFailure>>::default));
        let failure = DrawFailure {
            context: self.context.clone(),
            commit: self.commit,
            destination: dst,
        };
        if failures.is_some_and(|failures| {
            failures
                .try_borrow()
                .is_ok_and(|current| current.as_ref() == Some(&failure))
        }) {
            return Ok(());
        }
        let damage = self.local_damage(damage);
        if damage.is_empty() {
            return Ok(());
        }
        let Some(source_mapping) =
            FinishSourceMapping::for_draw(self.texture.size(), src, self.geometry.capture.size)
        else {
            return Ok(());
        };
        for mask in &self.geometry.masks {
            let mask_damage = damage
                .iter()
                .filter_map(|damage| damage.intersection(*mask))
                .collect::<Vec<_>>();
            if mask_damage.is_empty() {
                continue;
            }
            let clip = self.geometry.clip.unwrap_or(super::geometry::BlurClip {
                rect: Rectangle::from_size(self.geometry.capture.size),
                radius: [0.0; 4],
            });
            let mut uniforms = source_mapping.uniforms().to_vec();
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
                    "behind_opaque_border",
                    f32::from(u8::from(self.geometry.behind_opaque_border)),
                ),
                Uniform::new("alpha_mask", 1_i32),
                Uniform::new(
                    "alpha_mask_enabled",
                    if self.alpha_mask.is_some() {
                        1.0_f32
                    } else {
                        0.0_f32
                    },
                ),
                Uniform::new(
                    "alpha_mask_size",
                    self.alpha_mask.as_ref().map_or((1.0_f32, 1.0_f32), |mask| {
                        let size = mask.texture.size();
                        (size.w as f32, size.h as f32)
                    }),
                ),
                Uniform::new(
                    "blur_ignore_alpha",
                    self.alpha_mask.as_ref().map_or(0.0, |mask| mask.threshold),
                ),
            ]);
            uniforms.extend(finish_uniforms(self.finish));
            frame.override_default_tex_program(self.shaders.finish.clone(), uniforms);
            if let Err(error) = bind_texture(frame, self.alpha_mask.as_ref()) {
                frame.clear_tex_program_override();
                return Err(error);
            }
            let result = frame.render_texture_from_to(
                &self.texture,
                src,
                dst,
                &mask_damage,
                opaque_regions,
                Transform::Normal,
                self.alpha,
                None,
                &[],
            );
            let unbind = bind_texture(frame, None);
            frame.clear_tex_program_override();
            unbind?;
            if let Err(error) = result {
                let first = failures.is_none_or(|failures| {
                    failures
                        .try_borrow()
                        .map_or(true, |current| current.as_ref() != Some(&failure))
                });
                if let Some(failures) = failures
                    && let Ok(mut current) = failures.try_borrow_mut()
                {
                    *current = Some(failure.clone());
                }
                if first {
                    tracing::warn!(
                        output = self.output_name,
                        %error,
                        "disabled one optimized-blur sample until its visual state changes"
                    );
                }
                return Ok(());
            }
        }
        if let Some(failures) = failures
            && let Ok(mut current) = failures.try_borrow_mut()
        {
            *current = None;
        }
        Ok(())
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}
