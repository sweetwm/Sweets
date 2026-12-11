use std::time::Duration;

use smithay::utils::{Logical, Point, Rectangle};

use crate::{
    animation::{AnimationFrameSample, TransitionGeneration, interpolate_position_i32},
    desktop::{CycleDirection, ViewId},
    layout::LayoutRect,
};

use super::WorkspaceSwitchIntent;

/// input to the existing workspace projection, independent of its membership
#[derive(Clone, Copy)]
pub(super) enum Progress {
    Clocked { returning: bool },
    Driven(f64),
}

impl Default for Progress {
    fn default() -> Self {
        Self::Clocked { returning: false }
    }
}

use crate::shell::hit_test::SceneDamage;
use crate::shell::transition::motion::{MotionAccept, MotionCore};

#[derive(Clone, Copy)]
struct WorkspaceVisual {
    id: ViewId,
    outer: LayoutRect,
    content: LayoutRect,
    from: Point<i32, Logical>,
    to: Point<i32, Logical>,
}

#[derive(Clone, Copy)]
struct PendingWorkspaceSample {
    frame: AnimationFrameSample,
    progress: f64,
    endpoint: bool,
}

/// slides two memberships across one output using a clock or an input position
pub(in crate::shell) struct WorkspaceTransition {
    core: MotionCore,
    progress: Progress,
    workspace: crate::desktop::WorkspaceId,
    output_bounds: LayoutRect,
    source: Vec<WorkspaceVisual>,
    target: Vec<WorkspaceVisual>,
    accepted_progress: f64,
    pending: Option<PendingWorkspaceSample>,
}

impl WorkspaceTransition {
    pub(super) fn new(
        generation: TransitionGeneration,
        intent: WorkspaceSwitchIntent,
        source: Vec<(ViewId, LayoutRect, LayoutRect)>,
        target: Vec<(ViewId, LayoutRect, LayoutRect)>,
        previous: Option<&Self>,
    ) -> Option<Self> {
        if source.is_empty() && target.is_empty() && !matches!(intent.progress, Progress::Driven(_))
        {
            return None;
        }
        let vertical = intent.direction == sweets_config::WorkspaceAnimationDirection::Vertical;
        let distance = if vertical {
            intent.output_bounds.size.1
        } else {
            intent.output_bounds.size.0
        };
        if distance <= 0 {
            return None;
        }
        let sign = match intent.step {
            Some(CycleDirection::Next) => 1,
            Some(CycleDirection::Previous) => -1,
            None if intent.target.number() > intent.source.number() => 1,
            None => -1,
        };
        let incoming = axis_offset(vertical, sign * distance);
        let outgoing = axis_offset(vertical, -sign * distance);
        let source = source
            .into_iter()
            .map(|(id, outer, content)| {
                // the captured source already includes the accepted offset
                let (outer, content, from) = previous
                    .and_then(|old| {
                        let visual = old.visual(id)?;
                        Some((
                            visual.outer,
                            visual.content,
                            visual.offset(old.accepted_progress),
                        ))
                    })
                    .unwrap_or((outer, content, Point::default()));
                WorkspaceVisual {
                    id,
                    outer,
                    content,
                    from,
                    to: outgoing,
                }
            })
            .collect();
        let target = target
            .into_iter()
            .map(|(id, outer, content)| WorkspaceVisual {
                id,
                outer,
                content,
                from: previous
                    .and_then(|old| old.accepted_offset(id))
                    .unwrap_or(incoming),
                to: Point::default(),
            })
            .collect();
        Some(Self {
            core: MotionCore::new(generation, intent.output_name, intent.spec),
            progress: intent.progress,
            workspace: intent.target,
            output_bounds: intent.output_bounds,
            source,
            target,
            accepted_progress: 0.0,
            pending: None,
        })
    }

    pub(super) fn prepare(&mut self, sampled_at: Duration) -> bool {
        let (progress, endpoint) = match self.progress {
            Progress::Clocked { .. } => {
                let Some(sample) = self.core.begin_unbounded_sample(sampled_at) else {
                    return false;
                };
                sample
            }
            Progress::Driven(position) => {
                if position == self.accepted_progress {
                    self.pending = None;
                    return false;
                }
                if !self.core.begin_external_sample(sampled_at) {
                    return false;
                }
                (position, false)
            }
        };
        self.pending = Some(PendingWorkspaceSample {
            frame: self.core.frame(sampled_at),
            progress,
            endpoint,
        });
        true
    }

    /// returns true once the exact destination frame has been accepted.
    pub(super) fn accept(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        if matches!(self.progress, Progress::Driven(_)) {
            self.accepted_progress = pending.progress;
            return false;
        }
        match self.core.accept_frame(pending.frame, pending.endpoint) {
            MotionAccept::Rejected => false,
            MotionAccept::Running => {
                self.accepted_progress = pending.progress;
                false
            }
            MotionAccept::Endpoint => {
                self.accepted_progress = 1.0;
                true
            }
        }
    }

    pub(super) fn drive(&mut self, position: f64) -> bool {
        let Progress::Driven(current) = &mut self.progress else {
            return false;
        };
        if !position.is_finite() {
            return false;
        }
        let position = position.clamp(0.0, 1.0);
        let changed = *current != position;
        *current = position;
        changed
    }

    pub(in crate::shell) fn is_driven(&self) -> bool {
        matches!(self.progress, Progress::Driven(_))
    }

    pub(super) fn workspace(&self) -> crate::desktop::WorkspaceId {
        self.workspace
    }

    pub(super) fn commit_on_release(&mut self) {
        self.pending = None;
        self.progress = Progress::default();
    }

    pub(super) fn returning(&self) -> bool {
        matches!(self.progress, Progress::Clocked { returning: true })
    }

    pub(super) fn paces(&self) -> bool {
        self.pending.is_some()
            || match self.progress {
                Progress::Clocked { .. } => true,
                Progress::Driven(position) => position != self.accepted_progress,
            }
    }

    /// return from the renderer-accepted pose, discarding unpresented input
    pub(super) fn return_to_source(&mut self) {
        for visual in self.source.iter_mut().chain(&mut self.target) {
            let source = visual.from;
            visual.from = visual.offset(self.accepted_progress);
            visual.to = source;
        }
        self.accepted_progress = 0.0;
        self.pending = None;
        self.progress = Progress::Clocked { returning: true };
        self.core.restart();
    }

    pub(in crate::shell) fn output_name(&self) -> &str {
        self.core.output_name()
    }

    pub(in crate::shell) const fn generation(&self) -> crate::animation::TransitionGeneration {
        self.core.generation()
    }

    pub(super) fn has_pending_sample(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn contains(&self, id: ViewId) -> bool {
        self.visual(id).is_some()
    }

    pub(super) fn geometry(
        &self,
        id: ViewId,
        scene: bool,
    ) -> Option<(LayoutRect, LayoutRect, &str, LayoutRect)> {
        let visual = self.visual(id)?;
        let progress = self.progress(scene);
        let (outer, content) = visual.geometry(progress);
        let clip = sliding_frame_clip(self.output_bounds, visual.offset(progress));
        Some((outer, content, self.core.output_name(), clip))
    }

    pub(super) fn preview_target(&self, id: ViewId) -> Option<(LayoutRect, LayoutRect, &str)> {
        if !self.is_driven() && !self.returning() {
            return None;
        }
        let visual = self.target.iter().find(|visual| visual.id == id)?;
        Some((visual.outer, visual.content, self.output_name()))
    }

    pub(super) fn order(&self) -> impl Iterator<Item = ViewId> + '_ {
        self.source
            .iter()
            .map(|visual| visual.id)
            .chain(self.target.iter().map(|visual| visual.id))
    }

    /// the switch sweeps the whole output, so that is its damage.
    pub(super) fn damage(&self) -> Option<SceneDamage> {
        self.pending.map(|_| SceneDamage {
            id: self.core.damage_id().clone(),
            commit: self.core.damage_commit(),
            geometry: Rectangle::new(
                self.output_bounds.location.into(),
                self.output_bounds.size.into(),
            ),
            output_name: self.core.output_name().to_owned(),
            exclusive_output: true,
            special: false,
        })
    }

    fn progress(&self, scene: bool) -> f64 {
        if scene {
            self.pending
                .map_or(self.accepted_progress, |sample| sample.progress)
        } else {
            self.accepted_progress
        }
    }

    pub(super) fn accepted_offset(&self, id: ViewId) -> Option<Point<i32, Logical>> {
        self.visual(id)
            .map(|visual| visual.offset(self.accepted_progress))
    }

    fn visual(&self, id: ViewId) -> Option<&WorkspaceVisual> {
        self.source
            .iter()
            .chain(&self.target)
            .find(|visual| visual.id == id)
    }
}

impl WorkspaceVisual {
    fn offset(self, progress: f64) -> Point<i32, Logical> {
        Point::from((
            interpolate_position_i32(self.from.x, self.to.x, progress).unwrap_or(self.to.x),
            interpolate_position_i32(self.from.y, self.to.y, progress).unwrap_or(self.to.y),
        ))
    }

    fn geometry(self, progress: f64) -> (LayoutRect, LayoutRect) {
        let offset = self.offset(progress);
        (
            translate(self.outer, offset),
            translate(self.content, offset),
        )
    }
}

/// part of output a sliding workspace still covers
fn sliding_frame_clip(output: LayoutRect, offset: Point<i32, Logical>) -> LayoutRect {
    let bounds = Rectangle::<i32, Logical>::new(output.location.into(), output.size.into());
    let frame = Rectangle::new(translate(output, offset).location.into(), bounds.size);
    let clip = bounds
        .intersection(frame)
        .unwrap_or_else(|| Rectangle::new(frame.loc, (0, 0).into()));
    LayoutRect::new(clip.loc.into(), clip.size.into())
}

fn axis_offset(vertical: bool, amount: i32) -> Point<i32, Logical> {
    if vertical {
        Point::from((0, amount))
    } else {
        Point::from((amount, 0))
    }
}

fn translate(rect: LayoutRect, offset: Point<i32, Logical>) -> LayoutRect {
    LayoutRect::new(
        (
            rect.location.0.saturating_add(offset.x),
            rect.location.1.saturating_add(offset.y),
        ),
        rect.size,
    )
}
