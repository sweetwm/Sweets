//! The open transition for a layer-shell surface.
//!
//! A layer surface entering the scene is the same whole-object visibility
//! transition a window opening is, so this reuses [`WindowVisibilityFade`]
//! rather than adding a second state machine. Only the ownership differs, and
//! it differs in a way that keeps this cheap: a layer transition fences
//! nothing, holds no presented sample, and no transaction round waits on it,
//! so it is deliberately not a `PresentationOwner`. It settles with the
//! desktop through the one settle path and is otherwise self-contained.
//!
//! It also draws from the live surface tree rather than from a renderer-owned
//! image, which is what makes the opening half cheap and the closing half a
//! separate, gated slice: an unmapped surface has no live tree left to draw.

use std::time::Duration;

use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    wayland::shell::wlr_layer::{Anchor, Layer},
};
use sweets_config::{LayerAnimationSpec, LayerSlideOrigin, WindowAnimationDirection};
use tracing::debug;

use super::LayerScene;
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
pub(super) struct LayerOpenSample {
    pub(super) alpha: f32,
    pub(super) offset: (i32, i32),
}

/// One layer-shell surface entering the scene
pub(super) struct LayerOpenTransition {
    fade: WindowVisibilityFade,
    output_name: String,
}

impl LayerOpenTransition {
    /// Starts one surface travelling from hidden towards present.
    ///
    /// Returns `None` when the spec cannot carry a transition, so the caller
    /// stores nothing rather than holding an owner that will never animate.
    pub(super) fn entering(
        generation: TransitionGeneration,
        geometry: LayoutRect,
        output_name: String,
        spec: sweets_config::WindowAnimationSpec,
    ) -> Option<Self> {
        if !spec.enabled() || spec.duration().is_zero() {
            return None;
        }
        Some(Self {
            fade: WindowVisibilityFade::entering(generation, geometry, spec),
            output_name,
        })
    }

    pub(super) fn output_name(&self) -> &str {
        &self.output_name
    }

    pub(super) const fn generation(&self) -> TransitionGeneration {
        self.fade.generation()
    }

    pub(super) const fn has_pending(&self) -> bool {
        self.fade.has_pending()
    }

    pub(super) fn prepare(&mut self, sampled_at: Duration) -> bool {
        self.fade.prepare(sampled_at)
    }

    /// Accepts the sample the renderer just drew. Returns true once the
    /// travelled endpoint is accepted, which is this transition's signal to be
    /// retired
    pub(super) fn accept(&mut self) -> bool {
        self.fade.accept()
    }

    pub(super) fn sample(&self) -> LayerOpenSample {
        let sample = self.fade.scene_sample();
        let travelling = sample.effect == sweets_config::WindowAnimationType::Slide;
        LayerOpenSample {
            alpha: if travelling { 1.0 } else { sample.alpha },
            offset: sample.offset,
        }
    }

    pub(super) fn damage(&self) -> Option<SceneDamage> {
        self.fade.damage(&self.output_name, false)
    }
}

/// Why one layer surface will not animate
///
/// Each names itself in the admission log, because a dropped animation is
/// invisible in a settled frame and "it stopped animating" has to be answerable
/// without a capture
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LayerAnimationRefusal {
    /// Not mapped, or not yet placed on an output with a geometry
    Unplaced,
    /// `background` and `bottom` roots feed the optimized blur source, which an
    /// animating root would invalidate every frame on every output sampling it.
    /// That cost is unmeasured and the population that wants an animation is
    /// not there
    Layer,
    /// A `layer_rule` turned this surface's animation off
    Rule,
}

impl LayerAnimationRefusal {
    pub(crate) const fn reason(self) -> &'static str {
        match self {
            Self::Unplaced => "the surface is not mapped with a placed geometry",
            Self::Layer => "the surface is not on the top or overlay layer",
            Self::Rule => "a layer_rule turned this surface's animation off",
        }
    }
}

fn anchor_direction(anchor: Anchor) -> Option<WindowAnimationDirection> {
    const EDGES: [(Anchor, Anchor, WindowAnimationDirection); 4] = [
        (
            Anchor::TOP,
            Anchor::LEFT.union(Anchor::RIGHT),
            WindowAnimationDirection::Up,
        ),
        (
            Anchor::BOTTOM,
            Anchor::LEFT.union(Anchor::RIGHT),
            WindowAnimationDirection::Down,
        ),
        (
            Anchor::LEFT,
            Anchor::TOP.union(Anchor::BOTTOM),
            WindowAnimationDirection::Left,
        ),
        (
            Anchor::RIGHT,
            Anchor::TOP.union(Anchor::BOTTOM),
            WindowAnimationDirection::Right,
        ),
    ];
    EDGES
        .iter()
        .find(|(edge, perpendicular, _)| anchor == *edge || anchor == edge.union(*perpendicular))
        .map(|(_, _, direction)| *direction)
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
        let record = &self.records[index];
        let (Some(geometry), Some(output)) = (record.geometry, record.resolved_output.as_ref())
        else {
            return false;
        };
        let output_name = output.name();
        // The anchor is the layer scene's knowledge, so `auto` resolves here
        // rather than at the admission boundary that chose the spec. A
        // `layer_rule` override replaces the configured origin before that
        // resolution, so a rule naming an edge beats the anchor and a rule
        // naming `auto` beats a globally fixed direction.
        let anchor = record.surface.cached_state().anchor;
        let origin = record.appearance.animation_direction();
        let spec = origin
            .map_or(spec, |origin| spec.with_origin(origin))
            .resolved(anchor_direction(anchor));
        let geometry = LayoutRect::new(
            (geometry.loc.x, geometry.loc.y),
            (geometry.size.w, geometry.size.h),
        );
        let Some(open) =
            LayerOpenTransition::entering(generation, geometry, output_name.clone(), spec)
        else {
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
            // The resolved direction, not the configured one: `auto` is the
            // built-in default, so this is what says which edge the anchor
            // named - or that it named none and the slide became a fade.
            direction = spec.direction().name(),
            // Whether a `layer_rule` chose that direction, so a surface sliding
            // from an edge its anchor never named is answerable from the log.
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
    pub(super) fn open_sample(&self, index: usize) -> Option<LayerOpenSample> {
        self.records[index]
            .open
            .as_ref()
            .map(LayerOpenTransition::sample)
    }

    /// The damage one record's transition sweeps this frame
    pub(super) fn open_damage(&self, index: usize) -> Option<SceneDamage> {
        self.records[index].open.as_ref()?.damage()
    }
}
