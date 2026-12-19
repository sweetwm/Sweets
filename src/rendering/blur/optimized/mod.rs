use smithay::{
    backend::renderer::{
        Frame, FrameContext, Renderer,
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform, user_data::UserDataMap},
};

use crate::shell::SceneBlur;

use super::{
    alpha_mask::PreparedAlphaMask, failure::BlurDraw, finish::BlurFinishDraw,
    geometry::BlurGeometry, shaders::BlurShaders,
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
        _cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let context_matches = {
            let renderer = frame.renderer();
            renderer.as_ref().context_id() == self.context
        };
        if !context_matches {
            return Ok(());
        }
        let draw = BlurDraw {
            id: &self.id,
            output: &self.output_name,
            mode: sweets_config::BlurMode::Optimized,
            commit: self.commit,
            dst,
            transform: frame.transformation(),
        };
        if damage.is_empty() || draw.rejected(frame) {
            return Ok(());
        }
        let finish = BlurFinishDraw {
            geometry: &self.geometry,
            texture: &self.texture,
            program: &self.shaders.finish,
            alpha_mask: self.alpha_mask.as_ref(),
            finish: self.finish,
            alpha: self.alpha,
        };
        if let Err(error) = finish.draw(frame, src, dst, damage, opaque_regions) {
            draw.fail(frame);
            tracing::warn!(output = self.output_name, %error, "omitted optimized blur after final draw failed");
            return Err(error);
        }
        draw.succeeded(frame);
        Ok(())
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}
