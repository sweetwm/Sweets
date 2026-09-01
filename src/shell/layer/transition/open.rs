//! The open transition for a layer-shell surface.
//!
//! A layer surface entering the scene draws from its live surface tree, which
//! is what makes this half cheap: there is no renderer-owned image to capture,
//! qualify or retire. See [`super::close`] for the half that has one.

use std::time::Duration;

use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface, wayland::shell::wlr_layer::Layer,
};
use sweets_config::{LayerAnimationSpec, LayerSlideOrigin};
use tracing::debug;

use super::{LayerAnimationRefusal, projected_alpha, resolve_layer_slide, slide_direction};
use crate::shell::layer::LayerScene;
use crate::{
    animation::TransitionGeneration,
    layout::LayoutRect,
    shell::{hit_test::SceneDamage, transition::visibility::WindowVisibilityFade},
};

/// What the scene applies to one animating layer root for this frame.
///
/// Both members are whole-object: the offset moves the root and everything
/// drawn with it, and the alpha multiplies whatever opacity the layer rule
/// already resolved. There is no scale, because `zoom` is rejected for layer
/// surfaces at the config boundary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::shell::layer) struct LayerOpenSample {
    pub(in crate::shell::layer) alpha: f32,
    pub(in crate::shell::layer) offset: (i32, i32),
}

/// One layer-shell surface entering the scene
pub(in crate::shell::layer) struct LayerOpenTransition {
    fade: WindowVisibilityFade,
    output_name: String,
    /// Whether a slide takes the shared machine's alpha. See
    /// [`super::projected_alpha`]
    slide_fades: bool,
}

impl LayerOpenTransition {
    /// Starts one surface travelling from hidden towards present.
    ///
    /// Returns `None` when the spec cannot carry a transition, so the caller
    /// stores nothing rather than holding an owner that will never animate.
    pub(in crate::shell::layer) fn entering(
        generation: TransitionGeneration,
        geometry: LayoutRect,
        output_name: String,
        spec: sweets_config::WindowAnimationSpec,
        slide_fades: bool,
    ) -> Option<Self> {
        if !spec.enabled() || spec.duration().is_zero() {
            return None;
        }
        Some(Self {
            fade: WindowVisibilityFade::entering(generation, geometry, spec),
            output_name,
            slide_fades,
        })
    }

    pub(in crate::shell::layer) fn output_name(&self) -> &str {
        &self.output_name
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

    /// Accepts the sample the renderer just drew. Returns true once the
    /// travelled endpoint is accepted, which is this transition's signal to be
    /// retired
    pub(in crate::shell::layer) fn accept(&mut self) -> bool {
        self.fade.accept()
    }

    /// The pose the renderer last accepted, which is where this surface was
    /// actually drawn.
    ///
    /// `None` until one sample has been accepted: the image a close travels
    /// out of is a frame the renderer produced, so until there is one there is
    /// nothing to freeze. A sample still in flight was never presented, so the
    /// accepted one is the only valid source for an interruption.
    pub(in crate::shell::layer) fn accepted_offset(&self) -> Option<(i32, i32)> {
        self.fade
            .is_materialized()
            .then(|| self.fade.accepted_sample().offset)
    }

    pub(in crate::shell::layer) fn sample(&self) -> LayerOpenSample {
        let sample = self.fade.scene_sample();
        LayerOpenSample {
            alpha: projected_alpha(sample.effect, sample.alpha, self.slide_fades),
            offset: sample.offset,
        }
    }

    pub(in crate::shell::layer) fn damage(&self) -> Option<SceneDamage> {
        self.fade.damage(&self.output_name, false)
    }
}

impl LayerScene {
    /// Why the layer scene will not animate this surface, if it will not
    ///
    /// This answers only the half the layer scene owns. The caller adds the
    /// two it does not: whether the map changed the work area, and whether the
    /// session is locked
    pub(crate) fn open_animation_refusal(
        &self,
        surface: &WlSurface,
    ) -> Option<LayerAnimationRefusal> {
        let record = self
            .records
            .iter()
            .find(|record| record.surface.wl_surface() == surface)?;
        if !record.mapped || record.geometry.is_none() || record.resolved_output.is_none() {
            return Some(LayerAnimationRefusal::Unplaced);
        }
        if record.appearance.animation() == Some(false) {
            return Some(LayerAnimationRefusal::Rule);
        }
        if !matches!(record.layer, Layer::Top | Layer::Overlay) {
            return Some(LayerAnimationRefusal::Layer);
        }
        None
    }

    /// Starts the open transition for one mapped layer surface
    ///
    /// Returns whether a transition was installed, so the caller can schedule
    /// the first frame without asking a second question
    pub(crate) fn begin_open_transition(
        &mut self,
        surface: &WlSurface,
        generation: TransitionGeneration,
        spec: LayerAnimationSpec,
    ) -> bool {
        let Some(index) = self
            .records
            .iter()
            .position(|record| record.surface.wl_surface() == surface)
        else {
            return false;
        };
        let Some(geometry) = self.record_outer(index) else {
            return false;
        };
        let record = &self.records[index];
        let Some(output) = record.resolved_output.as_ref() else {
            return false;
        };
        let output_name = output.name();
        // The anchor is the layer scene's knowledge, so `auto` resolves here
        // rather than at the admission boundary that chose the spec.
        let anchor = record.anchor;
        let origin = record.appearance.animation_direction();
        let resolved = resolve_layer_slide(spec, origin, anchor);
        let spec = resolved.spec;
        let Some(open) = LayerOpenTransition::entering(
            generation,
            geometry,
            output_name.clone(),
            spec,
            resolved.slide_fades,
        ) else {
            debug!(
                layer = ?record.id,
                output = output_name,
                "declined a layer open animation: the configured spec cannot carry one"
            );
            return false;
        };
        debug!(
            layer = ?record.id,
            output = output_name,
            generation = generation.get(),
            effect = spec.effect().name(),
            // Whether the slide also fades, because `effect` prints `slide` for
            // both and "it travelled but did not fade" has to be answerable
            // from the log rather than from a capture.
            slide_fades = resolved.slide_fades,
            // The resolved direction, and only when it means something: a fade
            // has none, and printing the configuration's unused default beside
            // one made a degraded `auto` read exactly like a configured fade.
            direction = slide_direction(spec),
            // Which of the three ways it resolved: named outright, derived from
            // the anchor, or `auto` with no edge to derive - the last being the
            // only one that explains a slide arriving as a fade.
            origin = resolved.resolution.name(),
            // Whether a `layer_rule` chose it, so a surface entering from an
            // edge its anchor never named is answerable from the log.
            rule_direction = origin.map(LayerSlideOrigin::name),
            anchor = ?anchor,
            "started a layer open animation"
        );
        self.records[index].open = Some(open);
        true
    }

    /// Advances every live transition on one output towards this frame's time
    pub(crate) fn prepare_open_frame(&mut self, output_name: &str, sampled_at: Duration) -> bool {
        let mut prepared = false;
        for record in &mut self.records {
            if let Some(open) = &mut record.open
                && open.output_name() == output_name
            {
                prepared |= open.prepare(sampled_at);
            }
        }
        prepared
    }

    /// Accepts the samples one output just drew, retiring whatever finished
    ///
    /// Returns whether anything was accepted, which is the caller's signal to
    /// schedule the next frame
    pub(crate) fn accept_open_frame(&mut self, output_name: &str) -> bool {
        let mut accepted = false;
        let mut completed = Vec::new();
        for record in &mut self.records {
            let Some(open) = &mut record.open else {
                continue;
            };
            if open.output_name() != output_name || !open.has_pending() {
                continue;
            }
            accepted = true;
            if open.accept() {
                completed.push(record.id);
            }
        }
        for id in completed {
            if let Some(record) = self.records.iter_mut().find(|record| record.id == id) {
                record.open = None;
            }
        }
        accepted
    }

    /// Settles every live transition to its target at once
    ///
    /// Renderer loss, session lock, output power loss and output topology
    /// changes all reach this through the one settle path, so no call site
    /// enumerates the families itself
    pub(crate) fn settle_open_transitions(&mut self) -> bool {
        let mut settled = false;
        for record in &mut self.records {
            if record.open.take().is_some() {
                settled = true;
            }
        }
        settled
    }

    /// Every live transition, for the animation profiler
    pub(crate) fn open_animation_members(&self) -> Vec<(u64, u64, String)> {
        self.records
            .iter()
            .filter_map(|record| {
                let open = record.open.as_ref()?;
                Some((
                    record.id.number(),
                    open.generation().get(),
                    open.output_name().to_owned(),
                ))
            })
            .collect()
    }

    /// The sample one record's transition contributes to this frame
    ///
    /// An entering transition is released the moment it is built and is
    /// retired the moment it settles, so its existence is exactly the
    /// condition for drawing it; there is no third state to filter for
    pub(in crate::shell::layer) fn open_sample(&self, index: usize) -> Option<LayerOpenSample> {
        self.records[index]
            .open
            .as_ref()
            .map(LayerOpenTransition::sample)
    }

    /// The damage one record's transition sweeps this frame
    pub(in crate::shell::layer) fn open_damage(&self, index: usize) -> Option<SceneDamage> {
        self.records[index].open.as_ref()?.damage()
    }
}
