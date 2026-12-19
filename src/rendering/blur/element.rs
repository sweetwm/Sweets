use std::cell::RefCell;

use smithay::{
    backend::renderer::{
        Frame, FrameContext, Renderer,
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{GlesError, GlesFrame, GlesRenderer},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Physical, Rectangle, Scale, Transform, user_data::UserDataMap},
};

use crate::shell::SceneBlur;

use super::{
    alpha_mask::PreparedAlphaMask, capture::capture_and_blur, failure::BlurDraw,
    finish::BlurFinishDraw, geometry::BlurGeometry, parameters::BlurParameters,
    resources::BlurResources, shaders::BlurShaders,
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

    fn draw_scope(&self, dst: Rectangle<i32, Physical>, transform: Transform) -> BlurDraw<'_> {
        BlurDraw {
            id: &self.id,
            output: &self.output_name,
            mode: sweets_config::BlurMode::Scene,
            commit: self.commit,
            dst,
            transform,
        }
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
        if self.draw_scope(dst, frame.transformation()).rejected(frame) {
            return Ok(());
        }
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
        let Ok(resources) = resources.try_borrow() else {
            self.report_reentrancy(cache, "draw");
            return Ok(());
        };
        let draw = self.draw_scope(dst, frame.transformation());
        if damage.is_empty() || draw.rejected(frame) {
            return Ok(());
        }
        let Some(texture) = resources.texture().cloned() else {
            return Ok(());
        };
        drop(resources);
        let finish = BlurFinishDraw {
            geometry: &self.geometry,
            texture: &texture,
            program: &self.shaders.finish,
            alpha_mask: self.alpha_mask.as_ref(),
            finish: self.finish,
            alpha: self.alpha,
        };
        if let Err(error) = finish.draw(frame, src, dst, damage, opaque_regions) {
            draw.fail(frame);
            tracing::warn!(output = self.output_name, %error, "omitted scene blur after final draw failed");
            return Err(error);
        }
        draw.succeeded(frame);
        Ok(())
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}
