use smithay::utils::Rectangle;
use std::time::Duration;

use super::super::OverviewPresentation;
use crate::{
    animation::{AnimationFrameSample, TransitionGeneration},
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
    immediate: bool,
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
    clock: super::clock::Clock,
    probe: bool,
    pub(in crate::shell) motion: super::OverviewMotion,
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
        let viewport = intent.motion.is_viewport();
        let source_tiles = previous
            .map(|old| old.tiles(false))
            .or_else(|| intent.source.clone());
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
                let mut from = previous
                    .and_then(|old| old.output(&name))
                    .filter(|old| old.bounds == bounds)
                    .map_or_else(
                        || sample(if intent.source_open { 1.0 } else { 0.0 }),
                        |old| old.accepted,
                    );
                if (viewport
                    || previous.is_none()
                    || previous.is_some_and(|old| {
                        old.grid
                            .iter()
                            .find(|tile| {
                                tile.output_name == name && tile.workspace == selected.workspace
                            })
                            .is_none_or(|tile| tile.projection != selected.projection)
                    }))
                    && let Some(source) = source_tiles.as_ref().and_then(|tiles| {
                        tiles.iter().find(|tile| {
                            tile.output_name == name && tile.workspace == selected.workspace
                        })
                    })
                {
                    from.camera = Camera::between(selected.projection, source.projection);
                    if intent.source_open && previous.is_none() {
                        from.progress = 1.0;
                    }
                }
                let old_tile = previous.and_then(|old| {
                    old.grid.iter().find(|tile| {
                        tile.output_name == name && tile.workspace == selected.workspace
                    })
                });
                let timed_zoom = viewport
                    && intent.motion.direct()
                    && !intent.freeze_zoom
                    && spec.enabled()
                    && !spec.duration().is_zero()
                    && from.progress < 1.0
                    && previous
                        .is_some_and(|old| !matches!(old.clock, super::clock::Clock::Immediate));
                if timed_zoom && let Some(old) = old_tile {
                    from.camera = from
                        .camera
                        .translated(selected.projection.origin - old.projection.origin);
                }
                let immediate = matches!(intent.motion, super::OverviewMotion::Immediate)
                    || (intent.motion.direct()
                        && !timed_zoom
                        && (old_tile.is_none_or(|old| old.projection != selected.projection)
                            || previous.is_some_and(|old| {
                                matches!(old.clock, super::clock::Clock::Immediate)
                            })));
                let to = if intent.freeze_zoom {
                    sample(from.progress)
                } else {
                    sample(if showing { 1.0 } else { 0.0 })
                };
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
                    complete: intent.drive.is_none() && from == to,
                    immediate,
                    effects,
                })
            })
            .collect::<Vec<_>>();
        let immediate = outputs
            .iter()
            .all(|output| output.complete || output.immediate);
        Self {
            grid,
            generation,
            spec,
            clock: if immediate && intent.drive.is_none() {
                super::clock::Clock::Immediate
            } else {
                super::clock::Clock::new(intent.drive.map(|drive| drive.position))
            },
            probe: crate::rendering::profile_render(),
            motion: intent.motion,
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
                if let Some(viewport) = tile.projection.viewport {
                    let p = output.sample(scene).progress;
                    let bounds = Rectangle::<i32, smithay::utils::Logical>::new(
                        output.bounds.location.into(),
                        output.bounds.size.into(),
                    );
                    let lerp =
                        |a: i32, b: i32| (f64::from(a) + f64::from(b - a) * p).round() as i32;
                    tile.projection.viewport = Some(Rectangle::new(
                        (
                            lerp(bounds.loc.x, viewport.loc.x),
                            lerp(bounds.loc.y, viewport.loc.y),
                        )
                            .into(),
                        (
                            lerp(bounds.size.w, viewport.size.w),
                            lerp(bounds.size.h, viewport.size.h),
                        )
                            .into(),
                    ));
                }
                Some(tile)
            })
            .collect()
    }
}
mod frame;
