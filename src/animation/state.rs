use std::{fmt, time::Duration};

use super::{
    AnimationFrameSet, GeometryError, GeometryPoint, GeometryRect, GeometrySize, Timeline,
    TimelineError, interpolate_rect,
};

const MAX_TRANSITIONS: usize = 256;
const MAX_TRANSITION_OUTPUTS: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AnimationFrameEvent {
    Queued,
    Presented,
    NoDamage,
    Deferred,
    RenderFailed,
    OutputRemoved,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AnimationContinuation {
    Wait,
    RequestRedraw,
    ArmRecovery,
    Cancel,
}

pub(crate) const fn animation_continuation(
    event: AnimationFrameEvent,
    has_demand: bool,
) -> AnimationContinuation {
    match event {
        AnimationFrameEvent::Presented if has_demand => AnimationContinuation::RequestRedraw,
        AnimationFrameEvent::NoDamage if has_demand => AnimationContinuation::ArmRecovery,
        AnimationFrameEvent::OutputRemoved => AnimationContinuation::Cancel,
        AnimationFrameEvent::Queued
        | AnimationFrameEvent::Presented
        | AnimationFrameEvent::NoDamage
        | AnimationFrameEvent::Deferred
        | AnimationFrameEvent::RenderFailed => AnimationContinuation::Wait,
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct TransitionId(u64);

impl TransitionId {
    pub(crate) const fn value(self) -> u64 {
        self.0
    }

    #[cfg(test)]
    pub(crate) const fn test(value: u64) -> Self {
        Self(value)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum AnimationTarget {
    View(crate::desktop::ViewId),
    Closing(crate::desktop::ViewId),
    Synthetic(u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AnimationInteraction {
    Interactive,
    VisualOnly,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AnimationFamily {
    Open,
    Close,
    Move,
    Resize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TransitionOutput {
    pub(crate) name: String,
    pub(crate) bounds: GeometryRect,
    pub(crate) source: GeometryRect,
    pub(crate) source_content: GeometryRect,
    pub(crate) source_opacity: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AnimationTransitionDescriptor {
    pub(crate) target: AnimationTarget,
    pub(crate) destination: GeometryRect,
    pub(crate) destination_content: GeometryRect,
    pub(crate) destination_opacity: f64,
    pub(crate) clip: Option<GeometryRect>,
    pub(crate) blur_spread: f64,
    pub(crate) interaction: AnimationInteraction,
    pub(crate) family: AnimationFamily,
    pub(crate) outputs: Vec<TransitionOutput>,
    pub(crate) spec: sweets_config::AnimationSpec,
    pub(crate) ownership: Option<AnimationOwnership>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AnimationOwnership {
    pub(crate) source_output: String,
    pub(crate) destination_output: String,
    pub(crate) snapshot_source: Option<TransitionId>,
    pub(crate) source_order: usize,
    pub(crate) destination_order: usize,
    pub(crate) source_special: bool,
    pub(crate) destination_special: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AnimationProjection {
    pub(crate) transition: TransitionId,
    pub(crate) frame_generation: u64,
    pub(crate) sample: Duration,
    pub(crate) output_bounds: GeometryRect,
    pub(crate) geometry: GeometryRect,
    pub(crate) source: GeometryRect,
    pub(crate) destination: GeometryRect,
    pub(crate) content_geometry: GeometryRect,
    pub(crate) source_content: GeometryRect,
    pub(crate) destination_content: GeometryRect,
    pub(crate) clip: Option<GeometryRect>,
    pub(crate) opacity: f64,
    pub(crate) interaction: AnimationInteraction,
    pub(crate) family: AnimationFamily,
    pub(crate) progress: f64,
    pub(crate) done: bool,
}

impl AnimationProjection {
    pub(crate) fn offset(self) -> GeometryPoint {
        GeometryPoint {
            x: self.geometry.location.x - self.destination.location.x,
            y: self.geometry.location.y - self.destination.location.y,
        }
    }

    pub(crate) fn inverse_point(self, point: GeometryPoint) -> Option<GeometryPoint> {
        if self.interaction == AnimationInteraction::VisualOnly
            || (self.family == AnimationFamily::Open && self.opacity <= f64::EPSILON)
            || !contains(self.geometry, point)
            || self.clip.is_some_and(|clip| !contains(clip, point))
        {
            return None;
        }
        if matches!(self.family, AnimationFamily::Open | AnimationFamily::Resize) {
            let x = inverse_axis(
                point.x,
                self.geometry.location.x,
                self.geometry.size.width,
                self.destination.location.x,
                self.destination.size.width,
            )?;
            let y = inverse_axis(
                point.y,
                self.geometry.location.y,
                self.geometry.size.height,
                self.destination.location.y,
                self.destination.size.height,
            )?;
            return GeometryPoint::new(x, y).ok();
        }
        let offset = self.offset();
        GeometryPoint::new(point.x - offset.x, point.y - offset.y).ok()
    }
}

fn inverse_axis(
    value: f64,
    current_location: f64,
    current_size: f64,
    destination_location: f64,
    destination_size: f64,
) -> Option<f64> {
    if !value.is_finite()
        || !current_location.is_finite()
        || current_size <= 0.0
        || !destination_location.is_finite()
        || destination_size < 0.0
    {
        return None;
    }
    Some(destination_location + (value - current_location) / current_size * destination_size)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AnimationDemand {
    pub(crate) output_name: String,
    pub(crate) damage: GeometryRect,
    pub(crate) composition_required: bool,
    pub(crate) cleanup: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct AnimationLifecycleStats {
    pub(crate) started: u64,
    pub(crate) retargeted: u64,
    pub(crate) settled: u64,
    pub(crate) cancelled: u64,
    pub(crate) fallback: u64,
    pub(crate) submitted: u64,
    pub(crate) cleanup_submitted: u64,
    pub(crate) render_failures: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum AnimationError {
    TooManyTransitions,
    NoOutputs,
    TooManyOutputs,
    EmptyOutput,
    DuplicateOutput(String),
    DuplicateTarget,
    NonFiniteOpacity,
    OpacityOutOfRange,
    InvalidBlurSpread,
    Timing(TimelineError),
    Geometry(GeometryError),
}

impl fmt::Display for AnimationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyTransitions => formatter.write_str("animation transition limit reached"),
            Self::NoOutputs => formatter.write_str("animation transition has no outputs"),
            Self::TooManyOutputs => {
                formatter.write_str("animation transition has too many outputs")
            }
            Self::EmptyOutput => formatter.write_str("animation transition output name is empty"),
            Self::DuplicateOutput(output) => {
                write!(formatter, "duplicate animation output `{output}`")
            }
            Self::DuplicateTarget => {
                formatter.write_str("animation target already has an active transition")
            }
            Self::NonFiniteOpacity => formatter.write_str("animation opacity must be finite"),
            Self::OpacityOutOfRange => {
                formatter.write_str("animation opacity must be in 0.0..=1.0")
            }
            Self::InvalidBlurSpread => {
                formatter.write_str("animation blur spread must be finite and non-negative")
            }
            Self::Timing(error) => error.fmt(formatter),
            Self::Geometry(error) => error.fmt(formatter),
        }
    }
}

impl From<TimelineError> for AnimationError {
    fn from(value: TimelineError) -> Self {
        Self::Timing(value)
    }
}

impl From<GeometryError> for AnimationError {
    fn from(value: GeometryError) -> Self {
        Self::Geometry(value)
    }
}

#[derive(Clone, Debug)]
struct OutputState {
    name: String,
    bounds: GeometryRect,
    source: GeometryRect,
    source_content: GeometryRect,
    source_opacity: f64,
    last_submitted: Option<AnimationProjection>,
    endpoint_submitted: bool,
    cleanup_submitted: bool,
    timeline: Timeline,
    pending_first_sample: bool,
}

#[derive(Clone, Debug)]
struct Transition {
    id: TransitionId,
    target: AnimationTarget,
    destination: GeometryRect,
    destination_content: GeometryRect,
    destination_opacity: f64,
    clip: Option<GeometryRect>,
    blur_spread: f64,
    interaction: AnimationInteraction,
    family: AnimationFamily,
    outputs: Vec<OutputState>,
    ownership: Option<AnimationOwnership>,
}

#[derive(Debug, Default)]
pub(crate) struct AnimationState {
    next_id: u64,
    transitions: Vec<Transition>,
    latest_observation: Duration,
    latest_submitted_samples: Vec<(String, Duration, u64)>,
    stats: AnimationLifecycleStats,
}

impl AnimationState {
    pub(crate) fn start(
        &mut self,
        descriptor: AnimationTransitionDescriptor,
        start: Duration,
    ) -> Result<Option<TransitionId>, AnimationError> {
        validate_descriptor(&descriptor)?;
        if self
            .transitions
            .iter()
            .any(|transition| transition.target == descriptor.target)
        {
            return Err(AnimationError::DuplicateTarget);
        }
        let Some(timeline) = Timeline::from_config(0.0, 1.0, start, descriptor.spec)? else {
            self.stats.fallback = self.stats.fallback.saturating_add(1);
            tracing::trace!(?descriptor.target, "animation transition settled without a timeline");
            return Ok(None);
        };
        if self.transitions.len() == MAX_TRANSITIONS {
            return Err(AnimationError::TooManyTransitions);
        }
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = TransitionId(self.next_id);
        let outputs = descriptor
            .outputs
            .into_iter()
            .map(|output| OutputState {
                name: output.name,
                bounds: output.bounds,
                source: output.source,
                source_content: output.source_content,
                source_opacity: output.source_opacity,
                last_submitted: None,
                endpoint_submitted: false,
                cleanup_submitted: false,
                timeline,
                pending_first_sample: false,
            })
            .collect();
        self.transitions.push(Transition {
            id,
            target: descriptor.target,
            destination: descriptor.destination,
            destination_content: descriptor.destination_content,
            destination_opacity: descriptor.destination_opacity,
            clip: descriptor.clip,
            blur_spread: descriptor.blur_spread,
            interaction: descriptor.interaction,
            family: descriptor.family,
            outputs,
            ownership: descriptor.ownership,
        });
        self.stats.started = self.stats.started.saturating_add(1);
        tracing::trace!(transition = id.value(), ?descriptor.target, "started animation transition");
        Ok(Some(id))
    }

    pub(crate) fn start_on_next_frame(
        &mut self,
        descriptor: AnimationTransitionDescriptor,
    ) -> Result<Option<TransitionId>, AnimationError> {
        let id = self.start(descriptor, self.latest_observation)?;
        if let Some(id) = id
            && let Some(transition) = self.transitions.iter_mut().find(|item| item.id == id)
        {
            for output in &mut transition.outputs {
                output.pending_first_sample = true;
            }
        }
        Ok(id)
    }

    pub(crate) fn projections(
        &self,
        target: AnimationTarget,
        frames: &AnimationFrameSet,
    ) -> Vec<(String, AnimationProjection)> {
        let Some(transition) = self.transitions.iter().find(|item| item.target == target) else {
            return Vec::new();
        };
        transition
            .outputs
            .iter()
            .filter(|output| !output.endpoint_submitted)
            .filter_map(|output| {
                transition
                    .projection(output, frames)
                    .ok()
                    .map(|projection| (output.name.clone(), projection))
            })
            .collect()
    }

    pub(crate) fn take_submitted_projections(
        &mut self,
        target: AnimationTarget,
    ) -> Vec<(String, AnimationProjection)> {
        let Some(index) = self
            .transitions
            .iter()
            .position(|transition| transition.target == target)
        else {
            return Vec::new();
        };
        let transition = self.transitions.remove(index);
        self.stats.cancelled = self.stats.cancelled.saturating_add(1);
        tracing::trace!(
            transition = transition.id.value(),
            ?target,
            "froze animation transition at submitted pixels"
        );
        transition
            .outputs
            .iter()
            .filter(|output| !output.endpoint_submitted)
            .map(|output| {
                (
                    output.name.clone(),
                    output
                        .last_submitted
                        .unwrap_or_else(|| transition.source_projection(output)),
                )
            })
            .collect()
    }

    pub(crate) fn submitted_projections(
        &self,
        target: AnimationTarget,
    ) -> Vec<(String, AnimationProjection)> {
        let Some(transition) = self
            .transitions
            .iter()
            .find(|transition| transition.target == target)
        else {
            return Vec::new();
        };
        transition
            .outputs
            .iter()
            .filter(|output| !output.endpoint_submitted)
            .map(|output| {
                (
                    output.name.clone(),
                    output
                        .last_submitted
                        .unwrap_or_else(|| transition.source_projection(output)),
                )
            })
            .collect()
    }

    pub(crate) fn projection(
        &self,
        target: AnimationTarget,
        output_name: &str,
        frames: &AnimationFrameSet,
    ) -> Option<AnimationProjection> {
        let transition = self.transitions.iter().find(|item| item.target == target)?;
        let output = transition
            .outputs
            .iter()
            .find(|item| item.name == output_name)?;
        (!output.endpoint_submitted)
            .then(|| transition.projection(output, frames).ok())
            .flatten()
    }

    pub(crate) fn latest_interaction_projection(
        &self,
        target: AnimationTarget,
        output_name: &str,
        point: GeometryPoint,
    ) -> Option<Option<GeometryPoint>> {
        let transition = self.transitions.iter().find(|item| item.target == target)?;
        let projection = transition
            .outputs
            .iter()
            .filter(|output| output.name == output_name)
            .map(|output| {
                output.last_submitted.unwrap_or(AnimationProjection {
                    transition: transition.id,
                    frame_generation: 0,
                    sample: output.timeline.start(),
                    output_bounds: output.bounds,
                    geometry: output.source,
                    source: output.source,
                    destination: transition.destination,
                    content_geometry: output.source_content,
                    source_content: output.source_content,
                    destination_content: transition.destination_content,
                    clip: transition.clip,
                    opacity: output.source_opacity,
                    interaction: transition.interaction,
                    family: transition.family,
                    progress: 0.0,
                    done: false,
                })
            })
            .find(|projection| {
                contains(projection.geometry, point)
                    && projection.clip.is_none_or(|clip| contains(clip, point))
            });
        Some(projection.and_then(|projection| projection.inverse_point(point)))
    }

    pub(crate) fn opening_hides_popups(&self, target: AnimationTarget, output_name: &str) -> bool {
        self.transitions
            .iter()
            .find(|transition| {
                transition.target == target && transition.family == AnimationFamily::Open
            })
            .and_then(|transition| {
                transition
                    .outputs
                    .iter()
                    .find(|output| output.name == output_name)
                    .map(|output| {
                        output.last_submitted.map_or(
                            output.source.size != transition.destination.size,
                            |projection| {
                                !projection.done
                                    && projection.geometry.size != projection.destination.size
                            },
                        )
                    })
            })
            .unwrap_or(false)
    }

    pub(crate) fn demands(&self, frames: &AnimationFrameSet) -> Vec<AnimationDemand> {
        self.transitions
            .iter()
            .flat_map(|transition| {
                transition
                    .outputs
                    .iter()
                    .filter_map(|output| transition.demand(output, frames).ok().flatten())
            })
            .collect()
    }

    pub(crate) fn output_has_demand(&self, output_name: &str, frames: &AnimationFrameSet) -> bool {
        self.transitions.iter().any(|transition| {
            transition
                .outputs
                .iter()
                .find(|output| output.name == output_name)
                .is_some_and(|output| {
                    transition
                        .demand(output, frames)
                        .is_ok_and(|demand| demand.is_some())
                })
        })
    }

    pub(crate) fn has_output_demand(&self, output_name: &str) -> bool {
        self.transitions.iter().any(|transition| {
            transition
                .outputs
                .iter()
                .any(|output| output.name == output_name && !output.cleanup_submitted)
        })
    }

    pub(crate) fn has_target(&self, target: AnimationTarget) -> bool {
        self.transitions
            .iter()
            .any(|transition| transition.target == target)
    }

    pub(crate) fn ownership(&self, target: AnimationTarget) -> Option<&AnimationOwnership> {
        self.transitions
            .iter()
            .find(|transition| transition.target == target)?
            .ownership
            .as_ref()
    }

    pub(crate) fn output_requires_composition(
        &self,
        output_name: &str,
        frames: &AnimationFrameSet,
    ) -> bool {
        self.transitions.iter().any(|transition| {
            transition
                .outputs
                .iter()
                .find(|output| output.name == output_name)
                .and_then(|output| transition.demand(output, frames).ok().flatten())
                .is_some_and(|demand| demand.composition_required)
        })
    }

    pub(crate) fn record_submitted(&mut self, output_name: &str, frames: &AnimationFrameSet) {
        self.latest_observation = frames.observed_at();
        remember_sample(
            &mut self.latest_submitted_samples,
            output_name,
            frames.frame(output_name).sample(),
            frames.generation(),
        );
        for transition in &mut self.transitions {
            let Some(index) = transition
                .outputs
                .iter()
                .position(|output| output.name == output_name)
            else {
                continue;
            };
            if transition.outputs[index].endpoint_submitted {
                if !transition.outputs[index].cleanup_submitted {
                    transition.outputs[index].cleanup_submitted = true;
                    self.stats.cleanup_submitted = self.stats.cleanup_submitted.saturating_add(1);
                    tracing::trace!(
                        transition = transition.id.value(),
                        output = output_name,
                        "submitted animation cleanup frame"
                    );
                }
                continue;
            }
            if let Ok(projection) = transition.projection(&transition.outputs[index], frames) {
                transition.outputs[index].last_submitted = Some(projection);
                transition.outputs[index].endpoint_submitted = projection.done;
                self.stats.submitted = self.stats.submitted.saturating_add(1);
                if transition.outputs[index].pending_first_sample {
                    let previous = transition.outputs[index].timeline;
                    if let Ok(Some(timeline)) = Timeline::new(
                        0.0,
                        1.0,
                        projection.sample,
                        previous.duration(),
                        previous.timing(),
                    ) {
                        transition.outputs[index].timeline = timeline;
                    }
                    transition.outputs[index].pending_first_sample = false;
                }
                if projection.done
                    && !transition.cleanup_frame_intersects(&transition.outputs[index])
                {
                    transition.outputs[index].cleanup_submitted = true;
                    self.stats.cleanup_submitted = self.stats.cleanup_submitted.saturating_add(1);
                    tracing::trace!(
                        transition = transition.id.value(),
                        output = output_name,
                        "animation endpoint also cleaned an off-output projection"
                    );
                }
            }
        }
        self.retire_settled();
    }

    pub(crate) fn record_render_failure(&mut self, output_name: &str) {
        if self.transitions.iter().any(|transition| {
            transition
                .outputs
                .iter()
                .any(|output| output.name == output_name)
        }) {
            self.stats.render_failures = self.stats.render_failures.saturating_add(1);
            tracing::trace!(output = output_name, "animation output render failed");
        }
    }

    pub(crate) fn retarget(
        &mut self,
        id: TransitionId,
        destination: GeometryRect,
        destination_content: GeometryRect,
        destination_opacity: f64,
        spec: sweets_config::AnimationSpec,
        frames: &AnimationFrameSet,
    ) -> Result<bool, AnimationError> {
        validate_opacity(destination_opacity)?;
        let Some(transition) = self.transitions.iter_mut().find(|item| item.id == id) else {
            return Ok(false);
        };
        for output in &mut transition.outputs {
            let Some(timeline) =
                Timeline::from_config(0.0, 1.0, frames.frame(&output.name).sample(), spec)?
            else {
                self.cancel(id);
                return Ok(false);
            };
            if let Some(displayed) = output.last_submitted {
                output.source = displayed.geometry;
                output.source_content = displayed.content_geometry;
                output.source_opacity = displayed.opacity;
            }
            output.endpoint_submitted = false;
            output.cleanup_submitted = false;
            output.pending_first_sample = false;
            output.timeline = timeline;
        }
        transition.destination = destination;
        transition.destination_content = destination_content;
        transition.destination_opacity = destination_opacity;
        self.stats.retargeted = self.stats.retargeted.saturating_add(1);
        tracing::trace!(transition = id.value(), "retargeted animation transition");
        Ok(true)
    }

    pub(crate) fn cancel(&mut self, id: TransitionId) -> bool {
        let before = self.transitions.len();
        self.transitions.retain(|transition| transition.id != id);
        let cancelled = self.transitions.len() != before;
        if cancelled {
            self.stats.cancelled = self.stats.cancelled.saturating_add(1);
            tracing::trace!(transition = id.value(), "cancelled animation transition");
        }
        cancelled
    }

    pub(crate) fn cancel_all(&mut self) {
        let cancelled = self.transitions.len() as u64;
        self.transitions.clear();
        self.stats.cancelled = self.stats.cancelled.saturating_add(cancelled);
    }

    pub(crate) fn cancel_target_family(
        &mut self,
        target: AnimationTarget,
        family: AnimationFamily,
    ) -> bool {
        let before = self.transitions.len();
        self.transitions
            .retain(|transition| transition.target != target || transition.family != family);
        let cancelled = self.transitions.len() != before;
        if cancelled {
            self.stats.cancelled = self.stats.cancelled.saturating_add(1);
            tracing::trace!(?target, ?family, "cancelled animation family for target");
        }
        cancelled
    }

    pub(crate) fn settle_target(&mut self, target: AnimationTarget) -> bool {
        let Some(transition) = self
            .transitions
            .iter_mut()
            .find(|transition| transition.target == target)
        else {
            return false;
        };
        for output in &mut transition.outputs {
            output.endpoint_submitted = true;
            output.cleanup_submitted = false;
            output.pending_first_sample = false;
        }
        self.stats.cancelled = self.stats.cancelled.saturating_add(1);
        tracing::trace!(
            transition = transition.id.value(),
            ?target,
            "settled animation transition at stable target"
        );
        true
    }

    pub(crate) fn settle_all(&mut self) -> bool {
        let mut changed = false;
        let targets = self
            .transitions
            .iter()
            .map(|transition| transition.target)
            .collect::<Vec<_>>();
        for target in targets {
            changed |= self.settle_target(target);
        }
        changed
    }

    pub(crate) fn settle_family(&mut self, family: AnimationFamily) -> bool {
        let targets = self
            .transitions
            .iter()
            .filter_map(|transition| (transition.family == family).then_some(transition.target))
            .collect::<Vec<_>>();
        let mut changed = false;
        for target in targets {
            changed |= self.settle_target(target);
        }
        changed
    }

    pub(crate) fn retain_outputs(&mut self, output_names: &[String]) {
        let mut cancelled = 0_u64;
        for transition in &mut self.transitions {
            let ownership_removed = transition.ownership.as_ref().is_some_and(|ownership| {
                !output_names.contains(&ownership.source_output)
                    || !output_names.contains(&ownership.destination_output)
            });
            if ownership_removed {
                transition.outputs.clear();
            }
            transition
                .outputs
                .retain(|output| output_names.contains(&output.name));
            if transition.outputs.is_empty() {
                cancelled = cancelled.saturating_add(1);
            }
        }
        self.transitions
            .retain(|transition| !transition.outputs.is_empty());
        self.latest_submitted_samples
            .retain(|(output, _, _)| output_names.contains(output));
        self.stats.cancelled = self.stats.cancelled.saturating_add(cancelled);
    }

    pub(crate) fn capture_frames(&self, output_names: &[String]) -> AnimationFrameSet {
        let generation = output_names
            .iter()
            .filter_map(|name| {
                self.latest_submitted_samples
                    .iter()
                    .find_map(|(known, _, generation)| (known == name).then_some(*generation))
            })
            .max()
            .unwrap_or(0);
        let outputs = output_names.iter().map(|name| {
            let sample = self
                .latest_submitted_samples
                .iter()
                .find_map(|(known, sample, _)| (known == name).then_some(*sample))
                .unwrap_or(self.latest_observation);
            (name.clone(), sample)
        });
        AnimationFrameSet::new(generation, self.latest_observation, outputs).unwrap_or_else(|_| {
            AnimationFrameSet::new(generation, self.latest_observation, [])
                .expect("empty fallback frame set is valid")
        })
    }

    pub(crate) const fn stats(&self) -> AnimationLifecycleStats {
        self.stats
    }

    pub(crate) fn transition_count(&self) -> usize {
        self.transitions.len()
    }

    fn retire_settled(&mut self) {
        let before = self.transitions.len();
        self.transitions.retain(|transition| {
            !transition
                .outputs
                .iter()
                .all(|output| output.cleanup_submitted)
        });
        let settled = before.saturating_sub(self.transitions.len()) as u64;
        if settled != 0 {
            self.stats.settled = self.stats.settled.saturating_add(settled);
            tracing::trace!(settled, "settled animation transitions");
        }
    }
}

impl Transition {
    fn source_projection(&self, output: &OutputState) -> AnimationProjection {
        AnimationProjection {
            transition: self.id,
            frame_generation: 0,
            sample: output.timeline.start(),
            output_bounds: output.bounds,
            geometry: output.source,
            source: output.source,
            destination: self.destination,
            content_geometry: output.source_content,
            source_content: output.source_content,
            destination_content: self.destination_content,
            clip: self.clip,
            opacity: output.source_opacity,
            interaction: self.interaction,
            family: self.family,
            progress: 0.0,
            done: false,
        }
    }

    fn cleanup_frame_intersects(&self, output: &OutputState) -> bool {
        expand_rect(self.destination, self.blur_spread)
            .and_then(|damage| intersection(damage, output.bounds))
            .is_ok_and(|damage| damage.is_some())
    }

    fn projection(
        &self,
        output: &OutputState,
        frames: &AnimationFrameSet,
    ) -> Result<AnimationProjection, AnimationError> {
        if output.pending_first_sample {
            let mut projection = self.source_projection(output);
            projection.frame_generation = frames.generation();
            projection.sample = frames.frame(&output.name).sample();
            return Ok(projection);
        }
        let sample = frames.frame(&output.name).sample();
        let progress = output.timeline.value(sample)?;
        let clamped = output.timeline.clamped_progress(sample);
        let location_source = GeometryRect::new(output.source.location, self.destination.size);
        let position = interpolate_rect(location_source, self.destination, progress)?;
        let bounded = interpolate_rect(output.source, self.destination, clamped)?;
        let geometry = GeometryRect::new(position.location, bounded.size);
        let content_geometry =
            interpolate_rect(output.source_content, self.destination_content, clamped)?;
        let opacity =
            output.source_opacity + (self.destination_opacity - output.source_opacity) * clamped;
        validate_opacity(opacity)?;
        Ok(AnimationProjection {
            transition: self.id,
            frame_generation: frames.generation(),
            sample,
            output_bounds: output.bounds,
            geometry,
            source: output.source,
            destination: self.destination,
            content_geometry,
            source_content: output.source_content,
            destination_content: self.destination_content,
            clip: self.clip,
            opacity,
            interaction: self.interaction,
            family: self.family,
            progress: clamped,
            done: output.timeline.is_done(sample),
        })
    }

    fn demand(
        &self,
        output: &OutputState,
        frames: &AnimationFrameSet,
    ) -> Result<Option<AnimationDemand>, AnimationError> {
        if output.cleanup_submitted {
            return Ok(None);
        }
        let (current, composition_required, cleanup) = if output.endpoint_submitted {
            (self.destination, false, true)
        } else {
            (self.projection(output, frames)?.geometry, true, false)
        };
        let previous = output
            .last_submitted
            .map_or(output.source, |projection| projection.geometry);
        let damage = union_rect(union_rect(previous, current)?, self.destination)?;
        let damage = expand_rect(damage, self.blur_spread)?;
        let Some(damage) = intersection(damage, output.bounds)? else {
            return Ok(None);
        };
        Ok(Some(AnimationDemand {
            output_name: output.name.clone(),
            damage,
            composition_required,
            cleanup,
        }))
    }
}

fn validate_descriptor(descriptor: &AnimationTransitionDescriptor) -> Result<(), AnimationError> {
    validate_opacity(descriptor.destination_opacity)?;
    if !descriptor.blur_spread.is_finite() || descriptor.blur_spread < 0.0 {
        return Err(AnimationError::InvalidBlurSpread);
    }
    if descriptor.outputs.is_empty() {
        return Err(AnimationError::NoOutputs);
    }
    if descriptor.outputs.len() > MAX_TRANSITION_OUTPUTS {
        return Err(AnimationError::TooManyOutputs);
    }
    for (index, output) in descriptor.outputs.iter().enumerate() {
        validate_opacity(output.source_opacity)?;
        if output.name.is_empty() {
            return Err(AnimationError::EmptyOutput);
        }
        if descriptor.outputs[..index]
            .iter()
            .any(|known| known.name == output.name)
        {
            return Err(AnimationError::DuplicateOutput(output.name.clone()));
        }
    }
    if let Some(ownership) = &descriptor.ownership
        && (!descriptor
            .outputs
            .iter()
            .any(|output| output.name == ownership.source_output)
            || !descriptor
                .outputs
                .iter()
                .any(|output| output.name == ownership.destination_output))
    {
        return Err(AnimationError::NoOutputs);
    }
    Ok(())
}

fn validate_opacity(value: f64) -> Result<(), AnimationError> {
    if !value.is_finite() {
        return Err(AnimationError::NonFiniteOpacity);
    }
    if !(0.0..=1.0).contains(&value) {
        return Err(AnimationError::OpacityOutOfRange);
    }
    Ok(())
}

fn contains(rectangle: GeometryRect, point: GeometryPoint) -> bool {
    point.x >= rectangle.location.x
        && point.y >= rectangle.location.y
        && point.x < rectangle.location.x + rectangle.size.width
        && point.y < rectangle.location.y + rectangle.size.height
}

fn union_rect(first: GeometryRect, second: GeometryRect) -> Result<GeometryRect, GeometryError> {
    let left = first.location.x.min(second.location.x);
    let top = first.location.y.min(second.location.y);
    let right = (first.location.x + first.size.width).max(second.location.x + second.size.width);
    let bottom = (first.location.y + first.size.height).max(second.location.y + second.size.height);
    Ok(GeometryRect::new(
        GeometryPoint::new(left, top)?,
        GeometrySize::new(right - left, bottom - top)?,
    ))
}

fn expand_rect(rectangle: GeometryRect, spread: f64) -> Result<GeometryRect, GeometryError> {
    Ok(GeometryRect::new(
        GeometryPoint::new(rectangle.location.x - spread, rectangle.location.y - spread)?,
        GeometrySize::new(
            rectangle.size.width + spread * 2.0,
            rectangle.size.height + spread * 2.0,
        )?,
    ))
}

fn intersection(
    first: GeometryRect,
    second: GeometryRect,
) -> Result<Option<GeometryRect>, GeometryError> {
    let left = first.location.x.max(second.location.x);
    let top = first.location.y.max(second.location.y);
    let right = (first.location.x + first.size.width).min(second.location.x + second.size.width);
    let bottom = (first.location.y + first.size.height).min(second.location.y + second.size.height);
    if right <= left || bottom <= top {
        return Ok(None);
    }
    Ok(Some(GeometryRect::new(
        GeometryPoint::new(left, top)?,
        GeometrySize::new(right - left, bottom - top)?,
    )))
}

fn remember_sample(
    samples: &mut Vec<(String, Duration, u64)>,
    output: &str,
    sample: Duration,
    generation: u64,
) {
    if let Some((_, retained, retained_generation)) =
        samples.iter_mut().find(|(known, _, _)| known == output)
    {
        *retained = sample;
        *retained_generation = generation;
    } else if samples.len() < MAX_TRANSITION_OUTPUTS {
        samples.push((output.to_owned(), sample, generation));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use sweets_config::{AnimationSpec, Config};

    fn rectangle(x: f64, y: f64, width: f64, height: f64) -> GeometryRect {
        GeometryRect::new(
            GeometryPoint::new(x, y).expect("valid point"),
            GeometrySize::new(width, height).expect("valid size"),
        )
    }

    fn spec() -> AnimationSpec {
        Config::default().animations().window_move()
    }

    fn descriptor(outputs: Vec<TransitionOutput>) -> AnimationTransitionDescriptor {
        AnimationTransitionDescriptor {
            target: AnimationTarget::Synthetic(7),
            destination: rectangle(200.0, 20.0, 100.0, 80.0),
            destination_content: rectangle(200.0, 20.0, 100.0, 80.0),
            destination_opacity: 1.0,
            clip: Some(rectangle(0.0, 0.0, 400.0, 200.0)),
            blur_spread: 8.0,
            interaction: AnimationInteraction::Interactive,
            family: AnimationFamily::Move,
            outputs,
            spec: spec(),
            ownership: None,
        }
    }

    fn output(name: &str, x: f64, width: f64) -> TransitionOutput {
        TransitionOutput {
            name: name.to_owned(),
            bounds: rectangle(x, 0.0, width, 200.0),
            source: rectangle(0.0, 20.0, 100.0, 80.0),
            source_content: rectangle(0.0, 20.0, 100.0, 80.0),
            source_opacity: 0.5,
        }
    }

    fn frames(generation: u64, observed: u64, samples: &[(&str, u64)]) -> AnimationFrameSet {
        AnimationFrameSet::new(
            generation,
            Duration::from_millis(observed),
            samples
                .iter()
                .map(|(name, sample)| ((*name).to_owned(), Duration::from_millis(*sample))),
        )
        .expect("valid test frames")
    }

    #[test]
    fn scene_and_inverse_interaction_share_start_midpoint_and_endpoint() {
        let mut state = AnimationState::default();
        state
            .start(descriptor(vec![output("A", 0.0, 400.0)]), Duration::ZERO)
            .expect("valid transition")
            .expect("enabled transition");
        for sample in [0, 125, 250] {
            let frames = frames(9, sample, &[("A", sample)]);
            let projection = state
                .projection(AnimationTarget::Synthetic(7), "A", &frames)
                .expect("active projection");
            match sample {
                0 => assert_eq!(projection.geometry.location.x, 0.0),
                125 => assert!(
                    projection.geometry.location.x > 100.0
                        && projection.geometry.location.x < 200.0
                ),
                250 => assert_eq!(projection.geometry.location.x, 200.0),
                _ => unreachable!(),
            }
            let visual = GeometryPoint::new(projection.geometry.location.x + 20.0, 40.0)
                .expect("valid point");
            let stable = projection.inverse_point(visual).expect("interactive point");
            assert!((stable.x - 220.0).abs() < 0.001);
            assert_eq!(stable.y, 40.0);
        }
    }

    #[test]
    fn independent_output_samples_and_demand_are_owner_bounded() {
        let mut state = AnimationState::default();
        state
            .start(
                descriptor(vec![output("A", 0.0, 200.0), output("B", 200.0, 200.0)]),
                Duration::ZERO,
            )
            .expect("valid transition");
        let frames = frames(4, 100, &[("A", 100), ("B", 200)]);
        let a = state
            .projection(AnimationTarget::Synthetic(7), "A", &frames)
            .expect("A projection");
        let b = state
            .projection(AnimationTarget::Synthetic(7), "B", &frames)
            .expect("B projection");
        assert!(a.geometry.location.x < b.geometry.location.x);
        let demands = state.demands(&frames);
        assert_eq!(demands.len(), 2);
        assert!(demands.iter().any(|demand| demand.output_name == "A"));
        assert!(demands.iter().any(|demand| demand.output_name == "B"));

        let mut local = AnimationState::default();
        local
            .start(descriptor(vec![output("A", 0.0, 200.0)]), Duration::ZERO)
            .expect("valid transition");
        assert!(local.output_has_demand("A", &frames));
        assert!(!local.output_has_demand("B", &frames));
    }

    #[test]
    fn endpoint_requires_one_cleanup_submission_then_retires() {
        let mut state = AnimationState::default();
        state
            .start(descriptor(vec![output("A", 0.0, 400.0)]), Duration::ZERO)
            .expect("valid transition");
        let endpoint = frames(3, 250, &[("A", 250)]);
        assert!(state.output_requires_composition("A", &endpoint));
        state.record_submitted("A", &endpoint);
        assert!(!state.output_requires_composition("A", &endpoint));
        let demand = state.demands(&endpoint);
        assert_eq!(demand.len(), 1);
        assert!(demand[0].cleanup);
        state.record_submitted("A", &endpoint);
        assert_eq!(state.transition_count(), 0);
        assert_eq!(state.stats().settled, 1);
        assert_eq!(state.stats().cleanup_submitted, 1);
    }

    #[test]
    fn off_output_endpoint_submission_is_already_its_cleanup_frame() {
        let mut descriptor = descriptor(vec![output("A", 0.0, 100.0)]);
        descriptor.destination = rectangle(300.0, 20.0, 100.0, 80.0);
        descriptor.blur_spread = 0.0;
        let mut state = AnimationState::default();
        state
            .start(descriptor, Duration::ZERO)
            .expect("valid transition");
        let endpoint = frames(3, 250, &[("A", 250)]);
        assert!(state.output_has_demand("A", &endpoint));
        state.record_submitted("A", &endpoint);
        assert_eq!(state.transition_count(), 0);
        assert!(!state.has_output_demand("A"));
        assert_eq!(state.stats().settled, 1);
        assert_eq!(state.stats().cleanup_submitted, 1);
    }

    #[test]
    fn retarget_starts_from_last_submitted_pixels_not_future_prediction() {
        let mut state = AnimationState::default();
        let id = state
            .start(descriptor(vec![output("A", 0.0, 500.0)]), Duration::ZERO)
            .expect("valid transition")
            .expect("active transition");
        let submitted = frames(1, 80, &[("A", 80)]);
        let displayed = state
            .projection(AnimationTarget::Synthetic(7), "A", &submitted)
            .expect("displayed projection");
        state.record_submitted("A", &submitted);
        let retarget_frame = frames(2, 120, &[("A", 140)]);
        state
            .retarget(
                id,
                rectangle(-100.0, 20.0, 100.0, 80.0),
                rectangle(-100.0, 20.0, 100.0, 80.0),
                1.0,
                spec(),
                &retarget_frame,
            )
            .expect("retarget succeeds");
        let restarted = state
            .projection(AnimationTarget::Synthetic(7), "A", &retarget_frame)
            .expect("retargeted projection");
        assert_eq!(restarted.geometry, displayed.geometry);
    }

    #[test]
    fn resize_projection_keeps_outer_and_content_endpoints_exact() {
        let mut resize = descriptor(vec![output("A", 0.0, 800.0)]);
        resize.family = AnimationFamily::Resize;
        resize.destination = rectangle(300.0, -40.0, 500.0, 360.0);
        resize.destination_content = rectangle(308.0, -32.0, 484.0, 344.0);
        resize.clip = None;
        resize.outputs[0].source = rectangle(-100.0, 20.0, 300.0, 220.0);
        resize.outputs[0].source_content = rectangle(-94.0, 26.0, 288.0, 208.0);

        let mut state = AnimationState::default();
        state
            .start(resize.clone(), Duration::ZERO)
            .expect("valid resize")
            .expect("active resize");
        let start = state
            .projection(
                AnimationTarget::Synthetic(7),
                "A",
                &frames(1, 0, &[("A", 0)]),
            )
            .expect("source projection");
        assert_eq!(start.geometry, resize.outputs[0].source);
        assert_eq!(start.content_geometry, resize.outputs[0].source_content);
        assert_eq!(start.progress, 0.0);

        let middle = state
            .projection(
                AnimationTarget::Synthetic(7),
                "A",
                &frames(2, 125, &[("A", 125)]),
            )
            .expect("middle projection");
        assert!(middle.geometry.size.width > resize.outputs[0].source.size.width);
        assert!(middle.geometry.size.width < resize.destination.size.width);
        let mapped = middle
            .inverse_point(
                GeometryPoint::new(
                    middle.geometry.location.x + middle.geometry.size.width / 2.0,
                    middle.geometry.location.y + middle.geometry.size.height / 2.0,
                )
                .expect("valid midpoint"),
            )
            .expect("interactive resize maps to target");
        assert_eq!(
            mapped,
            GeometryPoint::new(
                resize.destination.location.x + resize.destination.size.width / 2.0,
                resize.destination.location.y + resize.destination.size.height / 2.0,
            )
            .expect("valid target midpoint")
        );

        let endpoint = state
            .projection(
                AnimationTarget::Synthetic(7),
                "A",
                &frames(3, 250, &[("A", 250)]),
            )
            .expect("target projection");
        assert_eq!(endpoint.geometry, resize.destination);
        assert_eq!(endpoint.content_geometry, resize.destination_content);
        assert_eq!(endpoint.progress, 1.0);
        assert!(endpoint.done);
    }

    #[test]
    fn open_projection_maps_only_visible_scaled_bounds_and_reaches_exact_target() {
        let mut open = descriptor(vec![output("A", 0.0, 800.0)]);
        open.family = AnimationFamily::Open;
        open.destination = rectangle(100.0, 50.0, 400.0, 300.0);
        open.destination_content = rectangle(108.0, 58.0, 384.0, 284.0);
        open.outputs[0].source = rectangle(140.0, 80.0, 320.0, 240.0);
        open.outputs[0].source_content = rectangle(146.4, 86.4, 307.2, 227.2);
        open.outputs[0].source_opacity = 0.0;
        open.clip = None;

        let mut state = AnimationState::default();
        state
            .start(open.clone(), Duration::ZERO)
            .expect("valid open")
            .expect("active open");
        assert!(state.opening_hides_popups(AnimationTarget::Synthetic(7), "A"));
        let start = state
            .projection(
                AnimationTarget::Synthetic(7),
                "A",
                &frames(1, 0, &[("A", 0)]),
            )
            .expect("source projection");
        assert_eq!(start.geometry, open.outputs[0].source);
        assert_eq!(start.opacity, 0.0);
        assert!(
            start
                .inverse_point(GeometryPoint::new(300.0, 200.0).expect("point"))
                .is_none()
        );

        let middle = state
            .projection(
                AnimationTarget::Synthetic(7),
                "A",
                &frames(2, 125, &[("A", 125)]),
            )
            .expect("middle projection");
        let mapped = middle
            .inverse_point(
                GeometryPoint::new(
                    middle.geometry.location.x + middle.geometry.size.width / 2.0,
                    middle.geometry.location.y + middle.geometry.size.height / 2.0,
                )
                .expect("visible center"),
            )
            .expect("interactive opening projection");
        assert_eq!(
            mapped,
            GeometryPoint::new(300.0, 200.0).expect("target center")
        );

        let endpoint = state
            .projection(
                AnimationTarget::Synthetic(7),
                "A",
                &frames(3, 250, &[("A", 250)]),
            )
            .expect("target projection");
        assert_eq!(endpoint.geometry, open.destination);
        assert_eq!(endpoint.content_geometry, open.destination_content);
        assert_eq!(endpoint.opacity, 1.0);
        assert!(endpoint.done);
        let endpoint_frames = frames(3, 250, &[("A", 250)]);
        state.record_submitted("A", &endpoint_frames);
        assert!(!state.opening_hides_popups(AnimationTarget::Synthetic(7), "A"));
    }

    #[test]
    fn close_projection_keeps_geometry_static_fades_exactly_and_rejects_input() {
        let view = crate::desktop::ViewId::test(31);
        let geometry = rectangle(100.0, 50.0, 400.0, 300.0);
        let mut close = descriptor(vec![output("A", 0.0, 800.0)]);
        close.target = AnimationTarget::Closing(view);
        close.family = AnimationFamily::Close;
        close.interaction = AnimationInteraction::VisualOnly;
        close.destination = geometry;
        close.destination_content = geometry;
        close.destination_opacity = 0.0;
        close.outputs[0].source = geometry;
        close.outputs[0].source_content = geometry;
        close.outputs[0].source_opacity = 1.0;
        close.spec = Config::default().animations().window_close();

        let mut state = AnimationState::default();
        state
            .start(close, Duration::ZERO)
            .expect("valid close")
            .expect("active close");
        for sample in [0, 100, 200] {
            let projection = state
                .projection(
                    AnimationTarget::Closing(view),
                    "A",
                    &frames(sample + 1, sample, &[("A", sample)]),
                )
                .expect("close projection");
            assert_eq!(projection.geometry, geometry);
            assert_eq!(projection.content_geometry, geometry);
            assert!((projection.opacity - (1.0 - projection.progress)).abs() < 0.000_001);
            assert_eq!(projection.done, sample == 200);
            if sample == 0 {
                assert_eq!(projection.opacity, 1.0);
            } else if sample == 200 {
                assert_eq!(projection.opacity, 0.0);
            } else {
                assert!(projection.opacity > 0.0 && projection.opacity < 1.0);
            }
            assert!(
                projection
                    .inverse_point(GeometryPoint::new(200.0, 100.0).expect("point"))
                    .is_none()
            );
        }
    }

    #[test]
    fn settling_one_animation_family_preserves_the_other() {
        let mut state = AnimationState::default();
        state
            .start(descriptor(vec![output("A", 0.0, 500.0)]), Duration::ZERO)
            .expect("valid move");
        let mut resize = descriptor(vec![output("A", 0.0, 500.0)]);
        resize.target = AnimationTarget::Synthetic(8);
        resize.family = AnimationFamily::Resize;
        resize.destination = rectangle(200.0, 20.0, 140.0, 100.0);
        resize.destination_content = rectangle(204.0, 24.0, 132.0, 92.0);
        state.start(resize, Duration::ZERO).expect("valid resize");

        assert!(state.settle_family(AnimationFamily::Resize));
        let sample = frames(1, 50, &[("A", 50)]);
        assert!(
            state
                .projection(AnimationTarget::Synthetic(7), "A", &sample)
                .is_some()
        );
        assert!(
            state
                .projection(AnimationTarget::Synthetic(8), "A", &sample)
                .is_none()
        );
    }

    #[test]
    fn cancelling_disappeared_open_target_does_not_touch_other_families() {
        let mut state = AnimationState::default();
        let mut open = descriptor(vec![output("A", 0.0, 500.0)]);
        open.family = AnimationFamily::Open;
        state.start(open, Duration::ZERO).expect("valid open");
        let mut resize = descriptor(vec![output("A", 0.0, 500.0)]);
        resize.target = AnimationTarget::Synthetic(8);
        resize.family = AnimationFamily::Resize;
        state.start(resize, Duration::ZERO).expect("valid resize");

        assert!(state.cancel_target_family(AnimationTarget::Synthetic(7), AnimationFamily::Open));
        assert!(!state.has_target(AnimationTarget::Synthetic(7)));
        assert!(state.has_target(AnimationTarget::Synthetic(8)));
    }

    #[test]
    fn visual_only_projection_never_maps_input_or_synthesizes_state() {
        let mut descriptor = descriptor(vec![output("A", 0.0, 400.0)]);
        descriptor.interaction = AnimationInteraction::VisualOnly;
        let mut state = AnimationState::default();
        state
            .start(descriptor, Duration::ZERO)
            .expect("valid transition");
        let frames = frames(1, 100, &[("A", 100)]);
        let projection = state
            .projection(AnimationTarget::Synthetic(7), "A", &frames)
            .expect("active projection");
        assert_eq!(
            projection.inverse_point(GeometryPoint::new(100.0, 40.0).expect("valid point")),
            None
        );
        assert_eq!(state.stats().submitted, 0);
        assert_eq!(state.stats().retargeted, 0);
    }

    #[test]
    fn input_uses_source_before_first_submission_and_the_named_output_afterward() {
        let mut state = AnimationState::default();
        state
            .start(
                descriptor(vec![output("A", 0.0, 200.0), output("B", 200.0, 200.0)]),
                Duration::ZERO,
            )
            .expect("valid transition");
        let source_point = GeometryPoint::new(20.0, 40.0).expect("valid point");
        assert_eq!(
            state.latest_interaction_projection(AnimationTarget::Synthetic(7), "A", source_point,),
            Some(Some(GeometryPoint::new(220.0, 40.0).expect("valid point")))
        );
        assert_eq!(
            state.latest_interaction_projection(AnimationTarget::Synthetic(7), "B", source_point,),
            Some(Some(GeometryPoint::new(220.0, 40.0).expect("valid point")))
        );

        let submitted = frames(12, 100, &[("A", 50), ("B", 150)]);
        state.record_submitted("A", &submitted);
        state.record_submitted("B", &submitted);
        let a = state
            .projection(AnimationTarget::Synthetic(7), "A", &submitted)
            .expect("A projection");
        let b = state
            .projection(AnimationTarget::Synthetic(7), "B", &submitted)
            .expect("B projection");
        assert_ne!(a.geometry.location.x, b.geometry.location.x);
        let a_visual =
            GeometryPoint::new(a.geometry.location.x + 20.0, 40.0).expect("valid A point");
        let b_visual =
            GeometryPoint::new(b.geometry.location.x + 20.0, 40.0).expect("valid B point");
        assert!(
            state
                .latest_interaction_projection(AnimationTarget::Synthetic(7), "A", a_visual,)
                .is_some_and(|mapped| mapped.is_some())
        );
        assert!(
            state
                .latest_interaction_projection(AnimationTarget::Synthetic(7), "B", b_visual,)
                .is_some_and(|mapped| mapped.is_some())
        );
    }

    #[test]
    fn capture_reuses_latest_submitted_sample_and_generation() {
        let mut state = AnimationState::default();
        state
            .start(descriptor(vec![output("A", 0.0, 400.0)]), Duration::ZERO)
            .expect("valid transition");
        let future = frames(40, 200, &[("A", 160)]);
        state.record_submitted("A", &future);
        let capture = state.capture_frames(&["A".to_owned()]);
        assert_eq!(capture.generation(), 40);
        assert_eq!(capture.frame("A").sample(), Duration::from_millis(160));
        assert_eq!(
            state.projection(AnimationTarget::Synthetic(7), "A", &capture),
            state.projection(AnimationTarget::Synthetic(7), "A", &future)
        );
    }

    #[test]
    fn zero_duration_falls_back_without_demand_or_live_owner() {
        let mut descriptor = descriptor(vec![output("A", 0.0, 400.0)]);
        descriptor.spec = sweets_config::load_source(
            std::path::Path::new("/test/animation-state.lua"),
            b"sweets.animations({ window_move = { duration = 0 } })",
        )
        .expect("zero-duration config is valid")
        .animations()
        .window_move();
        let mut state = AnimationState::default();
        assert_eq!(
            state
                .start(descriptor, Duration::ZERO)
                .expect("fallback is valid"),
            None
        );
        let frames = frames(1, 0, &[("A", 0)]);
        assert!(state.demands(&frames).is_empty());
        assert!(!state.has_output_demand("A"));
        assert_eq!(state.transition_count(), 0);
        assert_eq!(state.stats().fallback, 1);
    }

    #[test]
    fn target_has_one_transition_owner_and_damage_is_spread_then_output_clipped() {
        let mut state = AnimationState::default();
        let descriptor = descriptor(vec![output("A", 0.0, 120.0)]);
        state
            .start(descriptor.clone(), Duration::ZERO)
            .expect("valid transition");
        assert_eq!(
            state.start(descriptor, Duration::ZERO),
            Err(AnimationError::DuplicateTarget)
        );
        let demands = state.demands(&frames(1, 100, &[("A", 100)]));
        assert_eq!(demands.len(), 1);
        assert_eq!(demands[0].damage, rectangle(0.0, 12.0, 120.0, 96.0));
        assert!(demands[0].composition_required);
        assert!(!demands[0].cleanup);
    }

    #[test]
    fn move_transition_retains_stable_source_and_destination_ownership() {
        let mut descriptor = descriptor(vec![
            output("source", 0.0, 200.0),
            output("destination", 200.0, 200.0),
        ]);
        let ownership = AnimationOwnership {
            source_output: "source".to_owned(),
            destination_output: "destination".to_owned(),
            snapshot_source: None,
            source_order: 4,
            destination_order: 1,
            source_special: false,
            destination_special: true,
        };
        descriptor.ownership = Some(ownership.clone());
        let mut state = AnimationState::default();
        state
            .start(descriptor, Duration::ZERO)
            .expect("valid owned transition");
        assert_eq!(
            state.ownership(AnimationTarget::Synthetic(7)),
            Some(&ownership)
        );
    }

    #[test]
    fn production_start_submits_the_exact_source_before_advancing() {
        let mut state = AnimationState::default();
        state
            .start_on_next_frame(descriptor(vec![output("A", 0.0, 400.0)]))
            .expect("valid transition");
        let first = frames(10, 90, &[("A", 120)]);
        let projection = state
            .projection(AnimationTarget::Synthetic(7), "A", &first)
            .expect("first projection");
        assert_eq!(projection.geometry, rectangle(0.0, 20.0, 100.0, 80.0));
        state.record_submitted("A", &first);

        let later = frames(11, 150, &[("A", 150)]);
        let projection = state
            .projection(AnimationTarget::Synthetic(7), "A", &later)
            .expect("advancing projection");
        assert!(projection.geometry.location.x > 0.0);
        assert!(projection.geometry.location.x < 200.0);
    }

    #[test]
    fn interrupted_reversals_begin_at_submitted_pixels_at_quarter_samples() {
        for sample in [62, 125, 187] {
            let mut state = AnimationState::default();
            state
                .start(descriptor(vec![output("A", 0.0, 400.0)]), Duration::ZERO)
                .expect("valid transition");
            let submitted = frames(20, sample, &[("A", sample)]);
            let displayed = state
                .projection(AnimationTarget::Synthetic(7), "A", &submitted)
                .expect("displayed projection");
            state.record_submitted("A", &submitted);
            let held = state.take_submitted_projections(AnimationTarget::Synthetic(7));
            assert_eq!(held.len(), 1);
            assert_eq!(held[0].1.geometry, displayed.geometry);

            let mut reverse = descriptor(vec![output("A", 0.0, 400.0)]);
            reverse.destination = rectangle(0.0, 20.0, 100.0, 80.0);
            reverse.outputs[0].source = held[0].1.geometry;
            reverse.outputs[0].source_opacity = held[0].1.opacity;
            state
                .start_on_next_frame(reverse)
                .expect("reverse transition");
            let first = frames(21, sample + 30, &[("A", sample + 30)]);
            assert_eq!(
                state
                    .projection(AnimationTarget::Synthetic(7), "A", &first)
                    .expect("reverse first projection")
                    .geometry,
                displayed.geometry
            );
            state.record_submitted("A", &first);
            let endpoint = frames(22, sample + 280, &[("A", sample + 280)]);
            assert_eq!(
                state
                    .projection(AnimationTarget::Synthetic(7), "A", &endpoint)
                    .expect("reverse endpoint")
                    .geometry,
                rectangle(0.0, 20.0, 100.0, 80.0)
            );
        }
    }

    #[test]
    fn observing_submitted_pixels_does_not_cancel_a_live_transition() {
        let mut state = AnimationState::default();
        state
            .start(descriptor(vec![output("A", 0.0, 400.0)]), Duration::ZERO)
            .expect("valid transition");
        let submitted = frames(1, 100, &[("A", 100)]);
        state.record_submitted("A", &submitted);
        let observed = state.submitted_projections(AnimationTarget::Synthetic(7));
        assert_eq!(observed.len(), 1);
        assert!(state.has_target(AnimationTarget::Synthetic(7)));
        assert_eq!(state.stats().cancelled, 0);
    }

    #[test]
    fn settling_live_transitions_keeps_one_target_cleanup_frame() {
        let mut state = AnimationState::default();
        state
            .start(descriptor(vec![output("A", 0.0, 400.0)]), Duration::ZERO)
            .expect("valid transition");
        let submitted = frames(1, 100, &[("A", 100)]);
        state.record_submitted("A", &submitted);
        assert!(state.settle_all());
        assert!(!state.output_requires_composition("A", &submitted));
        let demands = state.demands(&submitted);
        assert_eq!(demands.len(), 1);
        assert!(demands[0].cleanup);
        state.record_submitted("A", &submitted);
        assert_eq!(state.transition_count(), 0);
    }

    #[test]
    fn render_failure_and_output_removal_are_bounded() {
        let mut state = AnimationState::default();
        state
            .start(descriptor(vec![output("A", 0.0, 400.0)]), Duration::ZERO)
            .expect("valid transition");
        let frames = frames(1, 100, &[("A", 100)]);
        state.record_render_failure("A");
        assert!(state.output_has_demand("A", &frames));
        assert_eq!(state.stats().render_failures, 1);
        state.retain_outputs(&["B".to_owned()]);
        assert_eq!(state.transition_count(), 0);
        assert_eq!(state.stats().cancelled, 1);
    }

    #[test]
    fn backend_continuation_is_output_paced_and_failure_safe() {
        assert_eq!(
            animation_continuation(AnimationFrameEvent::Queued, true),
            AnimationContinuation::Wait
        );
        assert_eq!(
            animation_continuation(AnimationFrameEvent::Deferred, true),
            AnimationContinuation::Wait
        );
        assert_eq!(
            animation_continuation(AnimationFrameEvent::Presented, true),
            AnimationContinuation::RequestRedraw
        );
        assert_eq!(
            animation_continuation(AnimationFrameEvent::NoDamage, true),
            AnimationContinuation::ArmRecovery
        );
        assert_eq!(
            animation_continuation(AnimationFrameEvent::RenderFailed, true),
            AnimationContinuation::Wait
        );
        assert_eq!(
            animation_continuation(AnimationFrameEvent::OutputRemoved, true),
            AnimationContinuation::Cancel
        );
        assert_eq!(
            animation_continuation(AnimationFrameEvent::Presented, false),
            AnimationContinuation::Wait
        );
    }
}
