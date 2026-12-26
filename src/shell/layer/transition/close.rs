use std::time::Duration;

use smithay::{
    output::Output,
    utils::{Logical, Rectangle},
    wayland::shell::wlr_layer::Layer,
};
use sweets_config::{
    LayerAnimationFamily, LayerAnimationOverride, SlideDistance, SlideOrigin,
    WindowAnimationDirection, WindowAnimationDistance, WindowAnimationSpec,
};
use tracing::debug;

use super::{
    LayerAnimationRefusal, LayerOpenTransition, LayerSlideBounds, LayerSlideResolution,
    SlideTravel, resolve_layer_slide,
};
use crate::{
    animation::TransitionGeneration,
    layout::LayoutRect,
    shell::{
        ImageId,
        hit_test::{
            SceneBlur, SceneBlurAlphaSource, SceneCloseFade, SceneDamage, SceneElement,
            SceneViewImage, project_window_blur,
        },
        layer::{LayerId, LayerScene},
        transition::visibility::{ResolvedVisibility, VisibilityDirection, WindowVisibilityFade},
    },
};

pub(crate) struct PendingLayerClose {
    id: LayerId,
    layer: Layer,
    map_order: u64,
    output_name: String,
    outer: LayoutRect,
    effects: Vec<SceneBlur>,
    shadow: Option<crate::shell::SceneBorder>,
    dim_around: Option<crate::shell::SceneDimAround>,
    spec: WindowAnimationSpec,
    direction: WindowAnimationDirection,
    travel: WindowAnimationDistance,
    resolution: LayerSlideResolution,
    distance: SlideDistance,
    rule: LayerAnimationOverride,
    interrupted_open: bool,
    block_out_from: sweets_config::BlockOutFrom,
}

impl PendingLayerClose {
    pub(crate) const fn id(&self) -> LayerId {
        self.id
    }
}

/// one layer-shell surface leaving the scene
pub(in crate::shell::layer) struct LayerCloseTransition {
    id: LayerId,
    layer: Layer,
    map_order: u64,
    output_name: String,
    effects: Vec<SceneBlur>,
    shadow: Option<crate::shell::SceneBorder>,
    dim_around: Option<crate::shell::SceneDimAround>,
    fade: WindowVisibilityFade,
    block_out_from: sweets_config::BlockOutFrom,
}

impl LayerCloseTransition {
    pub(in crate::shell::layer) fn output_name(&self) -> &str {
        &self.output_name
    }

    pub(in crate::shell::layer) const fn id(&self) -> LayerId {
        self.id
    }

    pub(in crate::shell::layer) const fn layer(&self) -> Layer {
        self.layer
    }

    /// this close's own identity, which its `LayerId` alone is not
    pub(in crate::shell::layer) const fn generation(&self) -> TransitionGeneration {
        self.fade.generation()
    }

    pub(in crate::shell::layer) const fn has_pending(&self) -> bool {
        self.fade.has_pending()
    }

    pub(in crate::shell::layer) fn prepare(&mut self, sampled_at: Duration) -> bool {
        self.fade.prepare(sampled_at)
    }

    pub(in crate::shell::layer) fn accept(&mut self) -> bool {
        self.fade.accept()
    }

    pub(in crate::shell::layer) fn scene_element(&self) -> SceneElement {
        let sample = self.fade.scene_sample();
        let alpha = sample.alpha;
        let effects = self
            .effects
            .iter()
            .cloned()
            .map(|mut effect| {
                effect.alpha *= alpha;
                if let Some(mask) = effect.alpha_mask.as_mut() {
                    mask.source = SceneBlurAlphaSource::Close {
                        from: sample.outer,
                        to: sample.geometry_outer,
                    };
                }
                project_window_blur(&mut effect, sample.outer, sample.scale, sample.offset);
                effect
            })
            .collect();
        // the image holds no shaped fill of its own, so the shadow travels
        // beside it exactly as the backdrop does
        let shadow = self.shadow.clone().map(|mut shadow| {
            shadow.fill = shadow.fill.scaled(alpha);
            crate::shell::hit_test::project_window_shadow(
                &mut shadow,
                sample.outer,
                sample.scale,
                sample.offset,
            );
            shadow
        });
        SceneElement::CloseFade(Box::new(SceneCloseFade {
            image: ImageId::Layer(self.id),
            generation: sample.generation,
            output_name: self.output_name.clone(),
            outer: sample.outer,
            geometry_outer: sample.geometry_outer,
            alpha,
            effect: sample.effect,
            effects,
            shadow_bounds: shadow.as_ref().map(|shadow| shadow.geometry),
            shadow,
            special: false,
            failure_is_fatal: true,
        }))
    }

    /// the dimmer this surface drew, fading with the close's progress
    pub(in crate::shell::layer) fn dim_around_element(&self) -> Option<SceneElement> {
        let mut dim = self.dim_around.clone()?;
        dim.fade(self.fade.scene_sample().visibility);
        Some(SceneElement::DimAround(dim))
    }

    pub(in crate::shell::layer) fn damage(&self) -> Option<SceneDamage> {
        self.fade.damage(&self.output_name, false)
    }
}

impl LayerScene {
    /// captures what a close would need, at the moment one record leaves the
    /// scene
    pub(in crate::shell::layer) fn stage_close(
        &mut self,
        index: usize,
        geometry: Option<Rectangle<i32, Logical>>,
    ) {
        if !self.records[index].mapped {
            return;
        }
        let interrupted = self.records[index].open.take();
        let refusal = if self.close_spec.is_none() {
            Some(LayerAnimationRefusal::Disabled)
        } else {
            self.close_animation_refusal(index, geometry, interrupted.as_ref())
        };
        if let Some(refusal) = refusal {
            debug!(
                layer = ?self.records[index].id,
                current_layer = ?self.records[index].layer,
                rule_animation = ?self.records[index].appearance.animation(LayerAnimationFamily::Close).enabled(),
                reason = refusal.reason(),
                "declined a layer close animation"
            );
            return;
        }
        let (Some(configured), Some(slot)) = (self.close_spec, LayerScene::outer_of(geometry))
        else {
            return;
        };
        let offset = interrupted
            .as_ref()
            .and_then(LayerOpenTransition::accepted_offset);
        let outer = offset.map_or(slot, |(x, y)| {
            LayoutRect::new((slot.location.0 + x, slot.location.1 + y), slot.size)
        });
        let record = &mut self.records[index];
        let Some(output) = record.resolved_output.clone() else {
            return;
        };
        let rule = record.appearance.animation(LayerAnimationFamily::Close);
        let bounds = LayerSlideBounds::new(outer, &output);
        let resolved = resolve_layer_slide(configured, rule, record.anchor, bounds);
        let effects = record.presented_blur.take().into_iter().collect::<Vec<_>>();
        // a remap must rasterize into a different texture while the close owns this one
        if effects.iter().any(|effect| effect.alpha_mask.is_some()) {
            record.blur_id = smithay::backend::renderer::element::Id::new();
        }
        self.pending_closes.push(PendingLayerClose {
            id: record.id,
            layer: record.layer,
            map_order: record.map_order,
            output_name: output.name(),
            outer,
            effects,
            shadow: record.presented_shadow.take(),
            dim_around: record.presented_dim.take(),
            spec: resolved.spec,
            direction: resolved.direction,
            travel: resolved.travel,
            resolution: resolved.resolution,
            distance: resolved.distance,
            rule,
            interrupted_open: offset.is_some(),
            block_out_from: record.appearance.block_out_from(),
        });
    }

    /// why this record will not animate its close, if it will not
    fn close_animation_refusal(
        &self,
        index: usize,
        geometry: Option<Rectangle<i32, Logical>>,
        interrupted: Option<&LayerOpenTransition>,
    ) -> Option<LayerAnimationRefusal> {
        let record = &self.records[index];
        if geometry.is_none() || record.resolved_output.is_none() {
            return Some(LayerAnimationRefusal::Unplaced);
        }
        if let Err(refusal) = record.animation_rule(LayerAnimationFamily::Close) {
            return Some(refusal);
        }
        if interrupted.is_some_and(|open| open.accepted_offset().is_none()) {
            return Some(LayerAnimationRefusal::Undrawn);
        }
        if self.close_holds_image(record.id) {
            return Some(LayerAnimationRefusal::Outgoing);
        }
        None
    }

    /// whether a close already owns this record's renderer image
    fn close_holds_image(&self, id: LayerId) -> bool {
        self.closing.iter().any(|close| close.id() == id)
            || self.pending_closes.iter().any(|pending| pending.id() == id)
    }

    /// one staged close, for the caller to arm with a generation
    pub(crate) fn take_pending_close(&mut self) -> Option<PendingLayerClose> {
        self.pending_closes.pop()
    }

    /// starts one staged close travelling towards hidden
    pub(crate) fn begin_close_transition(
        &mut self,
        pending: PendingLayerClose,
        generation: TransitionGeneration,
    ) -> bool {
        let spec = pending.spec;
        if !spec.enabled() || spec.duration().is_zero() {
            debug!(
                layer = ?pending.id,
                "declined a layer close animation: the configured spec cannot carry one"
            );
            return false;
        }
        let travel = SlideTravel::of(spec, pending.direction, pending.travel, pending.distance);
        debug!(
            layer = ?pending.id,
            output = pending.output_name,
            generation = generation.get(),
            effect = spec.effect().name(),
            duration_ms = spec.duration().milliseconds(),
            curve = ?spec.curve(),
            rule_effect = ?pending.rule.effect(),
            rule_duration_ms = pending.rule.duration().map(|duration| duration.milliseconds()),
            rule_curve = ?pending.rule.curve(),
            slide_fades = spec.slide_fades(),
            direction = travel.direction,
            origin = pending.resolution.name(),
            distance = travel.distance,
            distance_origin = travel.distance_origin,
            rule_direction = pending.rule.origin().map(SlideOrigin::name),
            rule_distance = pending.rule.distance().map(SlideDistance::kind),
            interrupted_open = pending.interrupted_open,
            frozen = ?pending.outer,
            "started a layer close animation"
        );
        self.closing.push(LayerCloseTransition {
            id: pending.id,
            layer: pending.layer,
            map_order: pending.map_order,
            output_name: pending.output_name,
            effects: pending.effects,
            shadow: pending.shadow,
            dim_around: pending.dim_around,
            fade: WindowVisibilityFade::travelling(
                generation,
                pending.outer,
                ResolvedVisibility::new(spec, pending.direction, pending.travel),
                1.0,
                VisibilityDirection::Out,
            )
            .with_transform_overshoot(),
            block_out_from: pending.block_out_from,
        });
        true
    }

    /// advances every live close on one output towards this frame's time
    pub(crate) fn prepare_close_frame(&mut self, output_name: &str, sampled_at: Duration) -> bool {
        let mut prepared = false;
        for close in &mut self.closing {
            if close.output_name() == output_name {
                prepared |= close.prepare(sampled_at);
            }
        }
        prepared
    }

    /// accepts the samples one output just drew, retiring whatever finished
    pub(crate) fn accept_close_frame(&mut self, output_name: &str) -> bool {
        let mut accepted = false;
        let mut completed = Vec::new();
        for close in &mut self.closing {
            if close.output_name() != output_name || !close.has_pending() {
                continue;
            }
            accepted = true;
            if close.accept() {
                completed.push((close.id(), close.generation()));
            }
        }
        self.closing
            .retain(|close| !completed.contains(&(close.id(), close.generation())));
        accepted
    }

    /// drops every close paced by an output this compositor no longer drives
    pub(in crate::shell::layer) fn retain_closes_on(&mut self, outputs: &[Output]) {
        self.closing.retain(|close| {
            let live = outputs
                .iter()
                .any(|output| output.name() == close.output_name());
            if !live {
                debug!(
                    layer = ?close.id(),
                    output = close.output_name(),
                    "settled a layer close animation: its output is gone"
                );
            }
            live
        });
        self.pending_closes.retain(|pending| {
            outputs
                .iter()
                .any(|output| output.name() == pending.output_name)
        });
    }

    /// settles every live close at once, releasing the images they hold.
    pub(crate) fn settle_close_transitions(&mut self) -> bool {
        let settled = !self.closing.is_empty() || !self.pending_closes.is_empty();
        self.closing.clear();
        self.pending_closes.clear();
        settled
    }

    #[cfg(test)]
    pub(crate) fn start_close_for_test(&mut self, output_name: &str, outer: LayoutRect) {
        let spec = sweets_config::AnimationsConfig::default()
            .layer_close()
            .visual();
        self.closing.push(LayerCloseTransition {
            id: LayerId(0),
            layer: Layer::Top,
            map_order: 0,
            output_name: output_name.to_owned(),
            effects: Vec::new(),
            shadow: None,
            dim_around: None,
            fade: WindowVisibilityFade::travelling(
                TransitionGeneration::FIRST,
                outer,
                ResolvedVisibility::new(
                    spec,
                    WindowAnimationDirection::Up,
                    WindowAnimationDistance::new(40).expect("test distance"),
                ),
                1.0,
                VisibilityDirection::Out,
            ),
            block_out_from: sweets_config::BlockOutFrom::default(),
        });
    }

    /// every live close, for the animation profiler.
    pub(crate) fn close_animation_members(&self) -> Vec<(u64, u64, String)> {
        self.closing
            .iter()
            .map(|close| {
                (
                    close.id().number(),
                    close.generation().get(),
                    close.output_name().to_owned(),
                )
            })
            .collect()
    }

    /// whether a close in flight on one output is replaced in this scene
    pub(in crate::shell::layer) fn closing_blocks(
        &self,
        purpose: crate::capture::ScenePurpose,
    ) -> bool {
        self.closing
            .iter()
            .any(|close| purpose.blocks(close.block_out_from))
    }

    /// a closing layer surface's own elements, for one scene purpose
    pub(in crate::shell::layer) fn close_scene_elements_for(
        &self,
        layers: &[Layer],
        purpose: crate::capture::ScenePurpose,
    ) -> Vec<(Layer, u64, SceneElement)> {
        self.closing
            .iter()
            .filter(|close| layers.contains(&close.layer()))
            .filter(|close| !purpose.blocks(close.block_out_from))
            .flat_map(|close| {
                std::iter::once(close.scene_element())
                    .chain(close.dim_around_element())
                    .chain(close.damage().map(SceneElement::Damage))
                    .map(|element| (close.layer, close.map_order, element))
            })
            .collect()
    }

    /// what one record's frame does for the renderer's image of it
    pub(in crate::shell::layer) fn close_image(
        &self,
        record: &crate::shell::layer::LayerRecord,
    ) -> SceneViewImage {
        let image = ImageId::Layer(record.id());
        // An outgoing image keeps its owner even if the remapped root now opts out.
        if self.close_holds_image(record.id()) {
            SceneViewImage::Retain(image)
        } else if self.close_spec.is_some()
            && record.animation_rule(LayerAnimationFamily::Close).is_ok()
        {
            SceneViewImage::Refresh(image)
        } else {
            SceneViewImage::Unrelated
        }
    }
}
