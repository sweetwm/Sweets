use std::time::Duration;

use smithay::{
    output::Output,
    utils::{Logical, Rectangle},
    wayland::shell::wlr_layer::Layer,
};
use sweets_config::{LayerSlideOrigin, WindowAnimationSpec};
use tracing::debug;

use super::{
    LayerAnimationRefusal, LayerOpenTransition, LayerSlideResolution, projected_alpha,
    resolve_layer_slide, slide_direction,
};
use crate::{
    animation::TransitionGeneration,
    layout::LayoutRect,
    shell::{
        ImageId,
        hit_test::{
            SceneBlur, SceneCloseFade, SceneDamage, SceneElement, SceneViewImage,
            project_window_blur,
        },
        layer::{LayerId, LayerScene},
        transition::visibility::{VisibilityDirection, WindowVisibilityFade},
    },
};

pub(crate) struct PendingLayerClose {
    id: LayerId,
    layer: Layer,
    output_name: String,
    outer: LayoutRect,
    effects: Vec<SceneBlur>,
    spec: WindowAnimationSpec,
    /// Whether a slide takes the shared machine's alpha. See
    /// [`super::projected_alpha`]
    slide_fades: bool,
    /// How the origin resolved, carried because the resolution happens while
    /// the record is still alive and the admission log is written a step later
    resolution: LayerSlideResolution,
    /// Whether a `layer_rule` chose the direction
    rule_direction: Option<&'static str>,
    /// Whether `outer` is an interrupted opening's pose rather than the
    /// surface's own slot. A surface leaving from somewhere its layout never
    /// put it is otherwise unexplainable from the log
    interrupted_open: bool,
}

impl PendingLayerClose {
    pub(crate) const fn id(&self) -> LayerId {
        self.id
    }
}

/// One layer-shell surface leaving the scene
pub(in crate::shell::layer) struct LayerCloseTransition {
    id: LayerId,
    layer: Layer,
    output_name: String,
    /// The backdrop the surface had on its last presented frame
    effects: Vec<SceneBlur>,
    fade: WindowVisibilityFade,
    /// Whether a slide takes the shared machine's alpha. See
    /// [`super::projected_alpha`]
    slide_fades: bool,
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

    pub(in crate::shell::layer) const fn generation(&self) -> TransitionGeneration {
        self.fade.generation()
    }

    pub(in crate::shell::layer) const fn has_pending(&self) -> bool {
        self.fade.has_pending()
    }

    pub(in crate::shell::layer) fn prepare(&mut self, sampled_at: Duration) -> bool {
        self.fade.prepare(sampled_at)
    }

    /// Accepts the sample the renderer just drew. Returns true once the hidden
    /// endpoint is accepted, which retires this transition and releases its
    /// image.
    pub(in crate::shell::layer) fn accept(&mut self) -> bool {
        self.fade.accept()
    }

    pub(in crate::shell::layer) fn scene_element(&self) -> SceneElement {
        let sample = self.fade.scene_sample();
        let alpha = projected_alpha(sample.effect, sample.alpha, self.slide_fades);
        let effects = self
            .effects
            .iter()
            .cloned()
            .map(|mut effect| {
                // Moves and blends with the sample, exactly as the window
                // families' outgoing effects do. A plain slide projects an
                // alpha of 1.0, so it still leaves whole.
                effect.alpha *= alpha;
                project_window_blur(&mut effect, sample.outer, sample.scale, sample.offset);
                effect
            })
            .collect();
        SceneElement::CloseFade(Box::new(SceneCloseFade {
            image: ImageId::Layer(self.id),
            generation: sample.generation,
            output_name: self.output_name.clone(),
            outer: sample.outer,
            geometry_outer: sample.geometry_outer,
            alpha,
            effect: sample.effect,
            effects,
            special: false,
            failure_is_fatal: true,
        }))
    }

    pub(in crate::shell::layer) fn damage(&self) -> Option<SceneDamage> {
        self.fade.damage(&self.output_name, false)
    }
}

impl LayerScene {
    /// Captures what a close would need, at the moment one record leaves the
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
                rule_animation = ?self.records[index].appearance.animation(),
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
        let Some(output_name) = record.resolved_output.as_ref().map(Output::name) else {
            return;
        };
        let origin = record.appearance.animation_direction();
        let resolved = resolve_layer_slide(configured, origin, record.anchor);
        self.pending_closes.push(PendingLayerClose {
            id: record.id,
            layer: record.layer,
            output_name,
            outer,
            // Whatever was last drawn, rather than what policy would resolve
            // now: the retained effect has to match the retained image.
            effects: record.presented_blur.take().into_iter().collect(),
            spec: resolved.spec,
            slide_fades: resolved.slide_fades,
            resolution: resolved.resolution,
            rule_direction: origin.map(LayerSlideOrigin::name),
            interrupted_open: offset.is_some(),
        });
    }

    /// Why this record will not animate its close, if it will not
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
        if record.appearance.animation() == Some(false) {
            return Some(LayerAnimationRefusal::Rule);
        }
        if !record.wants_close_image() {
            return Some(LayerAnimationRefusal::Layer);
        }
        if interrupted.is_some_and(|open| open.accepted_offset().is_none()) {
            return Some(LayerAnimationRefusal::Undrawn);
        }
        None
    }

    /// One staged close, for the caller to arm with a generation.
    pub(crate) fn take_pending_close(&mut self) -> Option<PendingLayerClose> {
        self.pending_closes.pop()
    }

    /// Starts one staged close travelling towards hidden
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
        debug!(
            layer = ?pending.id,
            output = pending.output_name,
            generation = generation.get(),
            effect = spec.effect().name(),
            // Whether the slide also fades, for the reason the opening half
            // records it: `effect` prints `slide` either way.
            slide_fades = pending.slide_fades,
            // Both only mean something for a slide, and the origin is what
            // distinguishes a configured fade from an `auto` that found no edge
            // to travel from. See `LayerSlideResolution`.
            direction = slide_direction(spec),
            origin = pending.resolution.name(),
            rule_direction = pending.rule_direction,
            // Whether this close froze an opening's pose instead of the
            // surface's slot, which is what says why it left from where it did
            interrupted_open = pending.interrupted_open,
            frozen = ?pending.outer,
            "started a layer close animation"
        );
        self.closing.push(LayerCloseTransition {
            id: pending.id,
            layer: pending.layer,
            output_name: pending.output_name,
            effects: pending.effects,
            fade: WindowVisibilityFade::travelling(
                generation,
                pending.outer,
                spec,
                1.0,
                VisibilityDirection::Out,
            ),
            slide_fades: pending.slide_fades,
        });
        true
    }

    /// Advances every live close on one output towards this frame's time.
    pub(crate) fn prepare_close_frame(&mut self, output_name: &str, sampled_at: Duration) -> bool {
        let mut prepared = false;
        for close in &mut self.closing {
            if close.output_name() == output_name {
                prepared |= close.prepare(sampled_at);
            }
        }
        prepared
    }

    /// Accepts the samples one output just drew, retiring whatever finished.
    pub(crate) fn accept_close_frame(&mut self, output_name: &str) -> bool {
        let mut accepted = false;
        let mut completed = Vec::new();
        for close in &mut self.closing {
            if close.output_name() != output_name || !close.has_pending() {
                continue;
            }
            accepted = true;
            if close.accept() {
                completed.push(close.id());
            }
        }
        self.closing
            .retain(|close| !completed.contains(&close.id()));
        accepted
    }

    /// Drops every close paced by an output this compositor no longer drives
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

    /// Settles every live close at once, releasing the images they hold.
    pub(crate) fn settle_close_transitions(&mut self) -> bool {
        let settled = !self.closing.is_empty() || !self.pending_closes.is_empty();
        self.closing.clear();
        self.pending_closes.clear();
        settled
    }

    /// Every live close, for the animation profiler.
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

    /// The scene elements every live close on one layer set contributes, with
    /// one damage element per transition after the content it sweeps
    pub(in crate::shell::layer) fn close_scene_elements_for(
        &self,
        layers: &[Layer],
    ) -> Vec<SceneElement> {
        let closing = || {
            self.closing
                .iter()
                .filter(|close| layers.contains(&close.layer()))
        };
        let mut elements = closing()
            .map(LayerCloseTransition::scene_element)
            .collect::<Vec<_>>();
        elements.extend(
            closing()
                .filter_map(LayerCloseTransition::damage)
                .map(SceneElement::Damage),
        );
        elements
    }

    /// What one record's frame does for the renderer's image of it
    ///
    /// A `LayerId` outlives an unmap, so a surface that unmaps and remaps while
    /// its own close is still travelling would replace, every frame, the image
    /// that close is drawn from: the outgoing ghost would show the incoming
    /// surface's content at the incoming surface's pose. Retain until the close
    /// retires, which is the rule a dragged window already follows
    pub(in crate::shell::layer) fn close_image(
        &self,
        record: &crate::shell::layer::LayerRecord,
    ) -> SceneViewImage {
        if self.close_spec.is_none() || !record.wants_close_image() {
            return SceneViewImage::Unrelated;
        }
        let image = ImageId::Layer(record.id());
        let outgoing = self.closing.iter().any(|close| close.id() == record.id())
            || self
                .pending_closes
                .iter()
                .any(|pending| pending.id() == record.id());
        if outgoing {
            SceneViewImage::Retain(image)
        } else {
            SceneViewImage::Refresh(image)
        }
    }
}
