use std::time::Duration;

use smithay::utils::{Logical, Point, Rectangle};

use crate::{
    animation::{AnimationFrameSample, TransitionGeneration, interpolate_i32},
    desktop::ViewId,
    layout::LayoutRect,
};

use super::WorkspaceSwitchIntent;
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

/// a numbered workspace switch slides two whole memberships across one output: the outgoing
/// workspace leaves, the incoming one arrives, and both ride one clock.
pub(in crate::shell) struct WorkspaceTransition {
    core: MotionCore,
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
        if source.is_empty() && target.is_empty() {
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
        let sign = if intent.target.number() > intent.source.number() {
            1
        } else {
            -1
        };
        let incoming = axis_offset(vertical, sign * distance);
        let outgoing = axis_offset(vertical, -sign * distance);
        let source = source
            .into_iter()
            .map(|(id, outer, content)| WorkspaceVisual {
                id,
                outer,
                content,
                from: previous
                    .and_then(|old| old.accepted_offset(id))
                    .unwrap_or_default(),
                to: outgoing,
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
            output_bounds: intent.output_bounds,
            source,
            target,
            accepted_progress: 0.0,
            pending: None,
        })
    }

    pub(super) fn prepare(&mut self, sampled_at: Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let Some((progress, endpoint)) = self.core.begin_sample(sampled_at) else {
            return false;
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

    fn accepted_offset(&self, id: ViewId) -> Option<Point<i32, Logical>> {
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
            interpolate_i32(self.from.x, self.to.x, progress).unwrap_or(self.to.x),
            interpolate_i32(self.from.y, self.to.y, progress).unwrap_or(self.to.y),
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

#[cfg(test)]
mod tests {
    use super::WorkspaceTransition;
    use crate::{
        animation::TransitionGeneration,
        desktop::{DesktopState, WorkspaceId},
        layout::LayoutRect,
    };
    use std::time::Duration;

    use super::super::WorkspaceSwitchIntent;

    fn intent(source: u8, target: u8) -> WorkspaceSwitchIntent {
        let animations = sweets_config::load_source(
            std::path::Path::new("/test/workspace.lua"),
            b"sweets.animations({ workspace_switch = { duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
        .expect("valid animation config")
        .animations();
        WorkspaceSwitchIntent {
            source: WorkspaceId::from_number(source).expect("workspace"),
            target: WorkspaceId::from_number(target).expect("workspace"),
            output_name: "test".to_owned(),
            output_bounds: LayoutRect::new((0, 0), (100, 80)),
            spec: animations.workspace_switch().animation(),
            direction: sweets_config::WorkspaceAnimationDirection::Horizontal,
        }
    }

    #[test]
    fn switch_starts_exactly_and_reverse_retargets_from_accepted_pixels() {
        let mut desktop = DesktopState::default();
        let first = desktop.create_view(false).expect("first view id");
        let second = desktop.create_view(false).expect("second view id");
        let geometry = LayoutRect::new((0, 0), (100, 80));
        let mut forward = WorkspaceTransition::new(
            TransitionGeneration::FIRST,
            intent(1, 2),
            vec![(first, geometry, geometry)],
            vec![(second, geometry, geometry)],
            None,
        )
        .expect("visible switch");

        assert!(forward.prepare(Duration::ZERO));
        assert_eq!(
            forward.geometry(first, true).map(|value| value.0.location),
            Some((0, 0))
        );
        assert_eq!(
            forward.geometry(second, true).map(|value| value.0.location),
            Some((100, 0))
        );
        assert!(!forward.accept());
        assert!(forward.prepare(Duration::from_millis(50)));
        assert!(!forward.accept());
        assert_eq!(
            forward.accepted_offset(first).map(|point| point.x),
            Some(-50)
        );
        assert_eq!(
            forward.accepted_offset(second).map(|point| point.x),
            Some(50)
        );

        let mut reverse = WorkspaceTransition::new(
            TransitionGeneration::FIRST.next(),
            intent(2, 1),
            vec![(second, geometry, geometry)],
            vec![(first, geometry, geometry)],
            Some(&forward),
        )
        .expect("reverse switch");
        assert!(reverse.prepare(Duration::from_millis(50)));
        assert_eq!(
            reverse.accepted_offset(second).map(|point| point.x),
            Some(50)
        );
        assert_eq!(
            reverse.accepted_offset(first).map(|point| point.x),
            Some(-50)
        );
        assert!(!reverse.accept());
        assert!(reverse.prepare(Duration::from_millis(150)));
        assert!(reverse.accept());
        assert_eq!(reverse.accepted_offset(first).map(|point| point.x), Some(0));
    }
}
