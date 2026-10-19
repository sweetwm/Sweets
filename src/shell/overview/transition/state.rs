use std::time::Duration;

use super::super::OverviewPresentation;
use crate::{
    animation::{AnimationFrameSample, Timeline, TransitionGeneration},
    desktop::WorkspaceId,
    desktop::overview::camera::Camera,
    layout::LayoutRect,
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct CameraSample {
    camera: Camera,
    progress: f64,
}

#[derive(Clone, Copy)]
struct Pending {
    frame: AnimationFrameSample,
    sample: CameraSample,
    endpoint: bool,
}

struct OutputCamera {
    name: String,
    bounds: LayoutRect,
    from: CameraSample,
    to: CameraSample,
    accepted: CameraSample,
    pending: Option<Pending>,
    accepted_at: Option<Duration>,
    complete: bool,
    effects: Vec<EffectWeight>,
}

struct EffectWeight {
    workspace: WorkspaceId,
    from: f32,
    to: f32,
    accepted: f32,
    pending: Option<f32>,
}

/// one camera generation retained until every output accepts its endpoint
pub(in crate::shell) struct OverviewTransition {
    pub(in crate::shell) grid: OverviewPresentation,
    generation: TransitionGeneration,
    spec: sweets_config::AnimationSpec,
    timeline: Option<Timeline>,
    probe: bool,
    outputs: Vec<OutputCamera>,
}

impl OverviewTransition {
    pub(in crate::shell) fn new(
        generation: TransitionGeneration,
        spec: sweets_config::AnimationSpec,
        intent: super::OverviewIntent,
        grid: OverviewPresentation,
        outputs: Vec<(String, LayoutRect)>,
        previous: Option<&Self>,
    ) -> Self {
        let showing = intent.showing;
        let outputs = outputs
            .into_iter()
            .filter_map(|(name, bounds)| {
                let selected = grid
                    .iter()
                    .find(|tile| tile.output_name == name && tile.selected)?;
                let sample = |progress| CameraSample {
                    camera: Camera::new(selected.projection, bounds, progress),
                    progress,
                };
                let from = previous
                    .and_then(|old| old.output(&name))
                    .filter(|old| old.bounds == bounds)
                    .map_or_else(
                        || sample(if intent.source_open { 1.0 } else { 0.0 }),
                        |old| old.accepted,
                    );
                let to = sample(if showing { 1.0 } else { 0.0 });
                tracing::debug!(
                    generation = generation.get(),
                    output = name,
                    progress = from.progress,
                    "rebased overview camera"
                );
                let effects = grid
                    .iter()
                    .filter(|tile| tile.output_name == name)
                    .map(|tile| {
                        let from = previous.map_or(
                            if !intent.source_open && tile.selected {
                                1.0
                            } else {
                                0.0
                            },
                            |old| old.effect_strength(&name, tile.workspace, false),
                        );
                        let to = if !showing && tile.selected { 1.0 } else { 0.0 };
                        EffectWeight {
                            workspace: tile.workspace,
                            from,
                            to,
                            accepted: from,
                            pending: None,
                        }
                    })
                    .collect();
                Some(OutputCamera {
                    name,
                    bounds,
                    from,
                    to,
                    accepted: from,
                    pending: None,
                    accepted_at: None,
                    complete: from == to,
                    effects,
                })
            })
            .collect();
        Self {
            grid,
            generation,
            spec,
            timeline: None,
            probe: crate::rendering::profile_render(),
            outputs,
        }
    }

    fn output(&self, name: &str) -> Option<&OutputCamera> {
        self.outputs.iter().find(|output| output.name == name)
    }

    pub(in crate::shell) fn progress(&self, name: &str, scene: bool) -> f64 {
        self.output(name)
            .map_or(1.0, |output| output.sample(scene).progress)
    }

    pub(in crate::shell) fn effect_strength(
        &self,
        name: &str,
        workspace: WorkspaceId,
        scene: bool,
    ) -> f32 {
        self.output(name)
            .and_then(|output| {
                output
                    .effects
                    .iter()
                    .find(|effect| effect.workspace == workspace)
            })
            .map_or(0.0, |effect| {
                if scene {
                    effect.pending.unwrap_or(effect.accepted)
                } else {
                    effect.accepted
                }
            })
    }

    pub(in crate::shell) fn tiles(&self, scene: bool) -> OverviewPresentation {
        self.grid
            .iter()
            .filter_map(|tile| {
                let output = self.output(&tile.output_name)?;
                let mut tile = tile.clone();
                tile.projection = output
                    .sample(scene)
                    .camera
                    .project(tile.projection, output.bounds);
                Some(tile)
            })
            .collect()
    }

    pub(in crate::shell) fn prepare(&mut self, name: &str, at: Duration) -> bool {
        let Some(output) = self.outputs.iter_mut().find(|output| output.name == name) else {
            return false;
        };
        if output.complete
            || output.accepted_at.is_some_and(|accepted| at <= accepted)
            || output
                .pending
                .is_some_and(|pending| at <= pending.frame.sampled_at())
        {
            return false;
        }
        let (progress, endpoint) = self.timeline.map_or((0.0, false), |timeline| {
            (timeline.bounded_progress(at), timeline.is_done(at))
        });
        output.pending = Some(Pending {
            frame: AnimationFrameSample::new(self.generation, at),
            sample: if endpoint {
                output.to
            } else {
                CameraSample {
                    camera: output.from.camera.interpolate(output.to.camera, progress),
                    progress: output.from.progress
                        + (output.to.progress - output.from.progress) * progress,
                }
            },
            endpoint,
        });
        for effect in &mut output.effects {
            effect.pending = Some(if endpoint {
                effect.to
            } else {
                effect.from + (effect.to - effect.from) * progress as f32
            });
        }
        true
    }

    pub(in crate::shell) fn accept(&mut self, name: &str) -> bool {
        let Some(output) = self.outputs.iter_mut().find(|output| output.name == name) else {
            return false;
        };
        let Some(pending) = output.pending.take() else {
            return false;
        };
        if pending.frame.generation() != self.generation {
            return false;
        }
        output.accepted = pending.sample;
        output.accepted_at = Some(pending.frame.sampled_at());
        output.complete = pending.endpoint;
        for effect in &mut output.effects {
            if let Some(value) = effect.pending.take() {
                effect.accepted = value;
            }
        }
        if self.timeline.is_none() {
            // first accepted source establishes one time origin for every output
            self.timeline =
                Timeline::from_config(true, 0.0, 1.0, pending.frame.sampled_at(), self.spec)
                    .ok()
                    .flatten();
        }
        if self.probe {
            tracing::debug!(
                generation = self.generation.get(),
                output = name,
                progress = output.accepted.progress,
                endpoint = pending.endpoint,
                "accepted overview camera"
            );
        }
        true
    }

    pub(in crate::shell) fn paces(&self, name: &str) -> bool {
        self.output(name).is_some_and(|output| !output.complete)
    }

    pub(in crate::shell) fn completed(&self) -> bool {
        self.outputs.iter().all(|output| output.complete)
    }
}

impl OutputCamera {
    fn sample(&self, scene: bool) -> CameraSample {
        if scene {
            self.pending.map_or(self.accepted, |pending| pending.sample)
        } else {
            self.accepted
        }
    }
}
