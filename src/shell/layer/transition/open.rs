//! the open transition for a layer-shell surface

use std::time::Duration;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use sweets_config::{LayerAnimationFamily, LayerAnimationSpec, SlideDistance, SlideOrigin};
use tracing::debug;

use super::{LayerAnimationRefusal, LayerSlideBounds, SlideTravel, resolve_layer_slide};
use crate::shell::layer::LayerScene;
use crate::{
    animation::TransitionGeneration,
    layout::LayoutRect,
    shell::{
        hit_test::SceneDamage,
        transition::visibility::{ResolvedVisibility, WindowVisibilityFade},
    },
};

/// what the scene applies to one animating layer root for this frame
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::shell::layer) struct LayerOpenSample {
    pub(in crate::shell::layer) alpha: f32,
    pub(in crate::shell::layer) visibility: f32,
    pub(in crate::shell::layer) offset: (i32, i32),
}

/// one layer-shell surface entering the scene
pub(in crate::shell::layer) struct LayerOpenTransition {
    fade: WindowVisibilityFade,
    output_name: String,
}

impl LayerOpenTransition {
    /// starts one surface travelling from hidden towards present
    pub(in crate::shell::layer) fn entering(
        generation: TransitionGeneration,
        geometry: LayoutRect,
        output_name: String,
        resolved: ResolvedVisibility,
    ) -> Option<Self> {
        let spec = resolved.spec();
        if !spec.enabled() || spec.duration().is_zero() {
            return None;
        }
        Some(Self {
            fade: WindowVisibilityFade::entering(generation, geometry, resolved)
                .with_transform_overshoot(),
            output_name,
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

    /// accepts the sample the renderer just drew. Returns true once the
    /// travelled endpoint is accepted, which is this transition's signal to be
    /// retired
    pub(in crate::shell::layer) fn accept(&mut self) -> bool {
        self.fade.accept()
    }

    pub(in crate::shell::layer) fn accepted_offset(&self) -> Option<(i32, i32)> {
        self.fade
            .is_materialized()
            .then(|| self.fade.accepted_sample().offset)
    }

    pub(in crate::shell::layer) fn sample(&self) -> LayerOpenSample {
        let sample = self.fade.scene_sample();
        LayerOpenSample {
            alpha: sample.alpha,
            visibility: sample.visibility,
            offset: sample.offset,
        }
    }

    pub(in crate::shell::layer) fn damage(&self) -> Option<SceneDamage> {
        self.fade.damage(&self.output_name, false)
    }
}

impl LayerScene {
    pub(crate) fn open_animation_refusal(
        &self,
        surface: &WlSurface,
    ) -> Option<LayerAnimationRefusal> {
        let Some(record) = self
            .records
            .iter()
            .find(|record| record.surface.wl_surface() == surface)
        else {
            return Some(LayerAnimationRefusal::Unplaced);
        };
        if !record.mapped || record.geometry.is_none() || record.resolved_output.is_none() {
            return Some(LayerAnimationRefusal::Unplaced);
        }
        record.animation_rule(LayerAnimationFamily::Open).err()
    }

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
        let anchor = record.anchor;
        let rule = record.appearance.animation(LayerAnimationFamily::Open);
        let resolved =
            resolve_layer_slide(spec, rule, anchor, LayerSlideBounds::new(geometry, output));
        let spec = resolved.spec;
        let travel = SlideTravel::of(spec, resolved.direction, resolved.travel, resolved.distance);
        let Some(open) = LayerOpenTransition::entering(
            generation,
            geometry,
            output_name.clone(),
            ResolvedVisibility::new(spec, resolved.direction, resolved.travel),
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
            duration_ms = spec.duration().milliseconds(),
            curve = ?spec.curve(),
            rule_effect = ?rule.effect(),
            rule_duration_ms = rule.duration().map(|duration| duration.milliseconds()),
            rule_curve = ?rule.curve(),
            slide_fades = spec.slide_fades(),
            direction = travel.direction,
            origin = resolved.resolution.name(),
            distance = travel.distance,
            distance_origin = travel.distance_origin,
            rule_direction = rule.origin().map(SlideOrigin::name),
            rule_distance = rule.distance().map(SlideDistance::kind),
            anchor = ?anchor,
            "started a layer open animation"
        );
        self.records[index].open = Some(open);
        true
    }

    /// advances every live transition on one output towards this frame's time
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

    /// accepts the samples one output just drew, retiring whatever finished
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

    /// settles every live transition to its target at once
    pub(crate) fn settle_open_transitions(&mut self) -> bool {
        let mut settled = false;
        for record in &mut self.records {
            if record.open.take().is_some() {
                settled = true;
            }
        }
        settled
    }

    /// every live transition, for the animation profiler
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

    /// the sample one record's transition contributes to this frame
    pub(in crate::shell::layer) fn open_sample(&self, index: usize) -> Option<LayerOpenSample> {
        self.records[index]
            .open
            .as_ref()
            .map(LayerOpenTransition::sample)
    }

    /// the damage one record's transition sweeps this frame
    pub(in crate::shell::layer) fn open_damage(&self, index: usize) -> Option<SceneDamage> {
        self.records[index].open.as_ref()?.damage()
    }
}
