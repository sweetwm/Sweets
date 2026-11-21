use std::cell::RefCell;

use smithay::{
    backend::renderer::{
        Frame, FrameContext, Renderer, Texture,
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{GlesError, GlesFrame, GlesRenderer, Uniform},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Physical, Rectangle, Scale, Transform, user_data::UserDataMap},
};

use crate::shell::SceneBlur;

use super::{
    alpha_mask::{PreparedAlphaMask, bind_texture},
    capture::capture_and_blur,
    geometry::BlurGeometry,
    parameters::BlurParameters,
    resources::BlurResources,
    shaders::{BlurShaders, FinishSourceMapping, finish_uniforms},
};

#[derive(Debug)]
pub(crate) struct SceneBlurRenderElement {
    id: Id,
    commit: CommitCounter,
    pub(super) geometry: BlurGeometry,
    parameters: BlurParameters,
    finish: sweets_config::BlurFinish,
    alpha: f32,
    shaders: BlurShaders,
    output_name: String,
    alpha_mask: Option<PreparedAlphaMask>,
}

struct FailureScope {
    context: smithay::backend::renderer::ContextId<smithay::backend::renderer::gles::GlesTexture>,
    size: smithay::utils::Size<i32, Buffer>,
    transform: Transform,
    destination: Rectangle<i32, Physical>,
}

/// latches the reentrancy report below
#[derive(Debug, Default)]
struct ReentrancyReported(std::cell::Cell<bool>);

impl SceneBlurRenderElement {
    pub(super) fn new(
        blur: &SceneBlur,
        geometry: BlurGeometry,
        parameters: BlurParameters,
        shaders: BlurShaders,
        alpha_mask: Option<PreparedAlphaMask>,
    ) -> Self {
        Self {
            id: blur.id.clone(),
            commit: blur.commit,
            geometry,
            parameters,
            finish: blur.finish,
            alpha: blur.alpha,
            shaders,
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

    /// reports one dropped frame caused by the element's resources already
    /// being borrowed, once per element
    fn report_reentrancy(&self, cache: &UserDataMap, stage: &str) {
        if cache
            .get_or_insert(ReentrancyReported::default)
            .0
            .replace(true)
        {
            return;
        }
        tracing::warn!(
            output = self.output_name,
            stage,
            "scene-blur resources were already borrowed; omitted the effect for this frame"
        );
    }

    fn record_failure(
        &self,
        resources: &mut BlurResources,
        scope: &FailureScope,
        error: &GlesError,
        stage: &str,
    ) {
        if resources.mark_failed(
            scope.context.clone(),
            scope.size,
            self.commit,
            scope.transform,
            scope.destination,
        ) {
            tracing::warn!(
                output = self.output_name,
                %error,
                stage,
                "disabled one scene-blur effect until its visual state changes"
            );
        }
    }
}

impl Element for SceneBlurRenderElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(smithay::utils::Size::<f64, Buffer>::from((
            f64::from(self.geometry.capture.size.w),
            f64::from(self.geometry.capture.size.h),
        )))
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

    fn is_framebuffer_effect(&self) -> bool {
        true
    }
}

impl RenderElement<GlesRenderer> for SceneBlurRenderElement {
    fn capture_framebuffer(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), GlesError> {
        let resources = cache.get_or_insert(RefCell::<BlurResources>::default);
        let Ok(mut resources) = resources.try_borrow_mut() else {
            self.report_reentrancy(cache, "capture");
            return Ok(());
        };
        let size = smithay::utils::Size::<i32, Buffer>::from((
            self.geometry.capture.size.w,
            self.geometry.capture.size.h,
        ));
        let context = {
            let renderer = frame.renderer();
            renderer.as_ref().context_id()
        };
        let scope = FailureScope {
            context,
            size,
            transform: frame.transformation(),
            destination: dst,
        };
        if resources.skip_failed(
            &scope.context,
            scope.size,
            self.commit,
            scope.transform,
            scope.destination,
        ) {
            return Ok(());
        }
        let prepare = {
            let mut renderer = frame.renderer();
            resources.prepare(renderer.as_mut(), size)
        };
        if let Err(error) = prepare {
            self.record_failure(&mut resources, &scope, &error, "allocation");
            return Ok(());
        }
        let result = resources.textures_mut().map_or(Ok(()), |textures| {
            capture_and_blur(frame, src, dst, textures, &self.shaders, self.parameters)
        });
        match result {
            Ok(()) => resources.mark_ready(),
            Err(error) => self.record_failure(&mut resources, &scope, &error, "capture-or-blur"),
        }
        Ok(())
    }

    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let Some(cache) = cache else {
            return Ok(());
        };
        let Some(resources) = cache.get::<RefCell<BlurResources>>() else {
            return Ok(());
        };
        let Ok(mut resources) = resources.try_borrow_mut() else {
            self.report_reentrancy(cache, "draw");
            return Ok(());
        };
        let damage = self.local_damage(damage);
        if damage.is_empty() {
            return Ok(());
        }
        let Some(texture) = resources.texture().cloned() else {
            return Ok(());
        };
        let Some(source_mapping) =
            FinishSourceMapping::for_draw(texture.size(), src, self.geometry.capture.size)
        else {
            return Ok(());
        };
        let mut failure = None;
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
                &texture,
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
                failure = Some(error);
                break;
            }
        }
        if let Some(error) = failure {
            let size = smithay::utils::Size::<i32, Buffer>::from((
                self.geometry.capture.size.w,
                self.geometry.capture.size.h,
            ));
            let context = {
                let renderer = frame.renderer();
                renderer.as_ref().context_id()
            };
            let scope = FailureScope {
                context,
                size,
                transform: frame.transformation(),
                destination: dst,
            };
            self.record_failure(&mut resources, &scope, &error, "final-draw");
        }
        Ok(())
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}
