use std::time::Duration;

use smithay::{
    backend::renderer::{element::Id, utils::CommitCounter},
    utils::{Logical, Point, Rectangle},
};

use crate::{
    animation::{AnimationFrameSample, Timeline, TransitionGeneration, interpolate_i32},
    desktop::ViewId,
    layout::LayoutRect,
};

use super::{ShellState, hit_test::SceneDamage};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct MoveGeometry {
    outer: LayoutRect,
    content: LayoutRect,
}

impl MoveGeometry {
    fn translated(self, offset: Point<i32, Logical>) -> Self {
        Self {
            outer: translated(self.outer, offset),
            content: translated(self.content, offset),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingMoveSample {
    frame: AnimationFrameSample,
    geometry: MoveGeometry,
    endpoint: bool,
}

#[derive(Clone, Copy, Debug)]
enum MovePhase {
    Source,
    Running(Timeline),
}

pub(super) struct WindowMovement {
    generation: TransitionGeneration,
    output_name: String,
    source: MoveGeometry,
    target: MoveGeometry,
    accepted: MoveGeometry,
    pending: Option<PendingMoveSample>,
    phase: MovePhase,
    spec: sweets_config::AnimationSpec,
    damage_id: Id,
    damage_commit: CommitCounter,
}

impl WindowMovement {
    fn new(
        generation: TransitionGeneration,
        output_name: String,
        source: MoveGeometry,
        target: MoveGeometry,
        spec: sweets_config::AnimationSpec,
    ) -> Self {
        Self {
            generation,
            output_name,
            source,
            target,
            accepted: source,
            pending: None,
            phase: MovePhase::Source,
            spec,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
        }
    }

    fn prepare(&mut self, sampled_at: Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (geometry, endpoint) = match self.phase {
            MovePhase::Source => (self.source, false),
            MovePhase::Running(timeline) => {
                let progress = timeline.bounded_progress(sampled_at);
                let geometry =
                    interpolate_geometry(self.source, self.target, progress).unwrap_or(self.target);
                (geometry, timeline.is_done(sampled_at))
            }
        };
        self.damage_commit.increment();
        self.pending = Some(PendingMoveSample {
            frame: AnimationFrameSample::new(self.generation, sampled_at),
            geometry,
            endpoint,
        });
        true
    }

    /// Returns true once the exact destination frame has been accepted
    fn accept(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        if pending.frame.generation() != self.generation {
            return false;
        }
        self.accepted = pending.geometry;
        match self.phase {
            MovePhase::Source => {
                let timeline =
                    Timeline::from_config(true, 0.0, 1.0, pending.frame.sampled_at(), self.spec)
                        .ok()
                        .flatten();
                if let Some(timeline) = timeline {
                    self.phase = MovePhase::Running(timeline);
                    false
                } else {
                    self.accepted = self.target;
                    true
                }
            }
            MovePhase::Running(_) if pending.endpoint => {
                self.accepted = self.target;
                true
            }
            MovePhase::Running(_) => false,
        }
    }

    fn accepted_geometry(&self) -> MoveGeometry {
        self.accepted
    }

    fn scene_geometry(&self) -> MoveGeometry {
        self.pending.map_or(self.accepted, |sample| sample.geometry)
    }

    fn scene_is_endpoint(&self) -> bool {
        self.pending.is_some_and(|sample| sample.endpoint)
    }

    fn output_name(&self) -> &str {
        &self.output_name
    }

    fn damage(&self, special: bool) -> Option<SceneDamage> {
        let pending = self.pending?;
        // Moving renderer elements already contribute exact old/new damage. This
        // swept region additionally covers transparent client pixels and the
        // largest retained blur support radius
        let geometry = union(
            self.accepted.outer,
            pending.geometry.outer,
            crate::rendering::MAX_EXPANDED_RADIUS,
        );
        Some(SceneDamage {
            id: self.damage_id.clone(),
            commit: self.damage_commit,
            geometry,
            output_name: self.output_name.clone(),
            special,
        })
    }
}

#[derive(Default)]
pub(super) struct MovementBatch {
    source_order: Vec<ViewId>,
    target_order: Vec<ViewId>,
    members: Vec<ViewId>,
}

impl ShellState {
    pub(crate) fn replace_animations_config(
        &mut self,
        animations: sweets_config::AnimationsConfig,
    ) -> bool {
        if self.animations == animations {
            return false;
        }
        let settle = !animations.enabled()
            || !animations.window_move().enabled()
            || animations.window_move().duration().is_zero();
        let settle_resize = !animations.enabled()
            || !animations.window_resize().enabled()
            || animations.window_resize().duration().is_zero();
        self.animations = animations;
        (settle && self.settle_window_movements()) | (settle_resize && self.settle_window_resizes())
    }

    pub(crate) fn prepare_window_move_frame(
        &mut self,
        output_name: &str,
        sampled_at: Duration,
    ) -> bool {
        let mut prepared = false;
        for view in &mut self.views {
            if let Some(movement) = &mut view.movement
                && movement.output_name() == output_name
            {
                prepared |= movement.prepare(sampled_at);
            }
        }
        prepared
    }

    /// Accepts one frozen output sample and returns whether cleanup or progress needs a frame
    pub(crate) fn accept_window_move_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.views.iter().any(|view| {
            view.movement.as_ref().is_some_and(|movement| {
                movement.output_name() == output_name && movement.pending.is_some()
            })
        });
        let completed = self
            .views
            .iter_mut()
            .filter_map(|view| {
                let movement = view.movement.as_mut()?;
                (movement.output_name() == output_name && movement.accept()).then_some(view.id())
            })
            .collect::<Vec<_>>();
        for id in completed {
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.movement = None;
            }
        }
        self.prune_movement_batch();
        accepted
    }

    pub(crate) fn window_move_paces_output(&self, output_name: &str) -> bool {
        self.views.iter().any(|view| {
            view.movement
                .as_ref()
                .is_some_and(|movement| movement.output_name() == output_name)
        })
    }

    pub(crate) fn window_move_blocks_scanout(&self, output_name: &str) -> bool {
        self.window_move_paces_output(output_name)
    }

    pub(crate) fn settle_window_movements(&mut self) -> bool {
        let changed = self.views.iter().any(|view| view.movement.is_some());
        for view in &mut self.views {
            view.movement = None;
        }
        self.movement_batch = MovementBatch::default();
        changed
    }

    pub(super) fn begin_ready_window_movements(
        &mut self,
        source_order: Vec<ViewId>,
        target_order: Vec<ViewId>,
        candidates: Vec<(
            ViewId,
            LayoutRect,
            LayoutRect,
            String,
            LayoutRect,
            LayoutRect,
        )>,
    ) {
        let spec = self.animations.window_move();
        let enabled = self.animations.enabled() && spec.enabled() && !spec.duration().is_zero();
        let generation = self.next_move_generation;
        self.next_move_generation = self.next_move_generation.next();
        let mut members = Vec::new();
        for (id, source_outer, source_content, source_output, target_outer, target_content) in
            candidates
        {
            let compatible = enabled
                && source_output == self.desktop.output_name_for_view(id).unwrap_or_default()
                && source_outer.size == target_outer.size
                && source_content.size == target_content.size
                && translation(source_outer, target_outer)
                    == translation(source_content, target_content)
                && source_outer.location != target_outer.location
                && self.desktop.is_visible(id);
            let Some(view) = self.views.iter_mut().find(|view| view.id() == id) else {
                continue;
            };
            if !compatible {
                view.movement = None;
                continue;
            }
            let source = MoveGeometry {
                outer: source_outer,
                content: source_content,
            };
            let target = MoveGeometry {
                outer: target_outer,
                content: target_content,
            };
            view.movement = Some(WindowMovement::new(
                generation,
                source_output,
                source,
                target,
                spec,
            ));
            members.push(id);
        }
        members = self
            .views
            .iter()
            .filter(|view| view.movement.is_some())
            .map(|view| view.id())
            .collect();
        if members.is_empty() {
            self.prune_movement_batch();
            return;
        }
        self.movement_batch = MovementBatch {
            source_order,
            target_order,
            members,
        };
    }

    pub(super) fn movement_presentation_order(&self) -> Option<Vec<ViewId>> {
        if self.movement_batch.members.is_empty() {
            return None;
        }
        let source_pending = self.movement_batch.members.iter().any(|id| {
            self.views
                .iter()
                .find(|view| view.id() == *id)
                .and_then(|view| view.movement.as_ref())
                .is_some_and(|movement| matches!(movement.phase, MovePhase::Source))
        });
        if source_pending {
            return Some(self.movement_batch.source_order.clone());
        }
        let overlay = self
            .movement_batch
            .source_order
            .iter()
            .copied()
            .filter(|id| {
                self.views
                    .iter()
                    .find(|view| view.id() == *id)
                    .and_then(|view| view.movement.as_ref())
                    .is_some_and(|movement| !movement.scene_is_endpoint())
            })
            .collect::<Vec<_>>();
        Some(
            overlay
                .iter()
                .copied()
                .chain(
                    self.movement_batch
                        .target_order
                        .iter()
                        .copied()
                        .filter(|id| !overlay.contains(id)),
                )
                .collect(),
        )
    }

    pub(super) fn movement_accepted_target(
        &self,
        id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect, &str)> {
        let movement = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .movement
            .as_ref()?;
        let geometry = movement.accepted_geometry();
        Some((geometry.outer, geometry.content, movement.output_name()))
    }

    pub(super) fn movement_offset(&self, id: ViewId, scene: bool) -> Point<i32, Logical> {
        let Some(movement) = self
            .views
            .iter()
            .find(|view| view.id() == id)
            .and_then(|view| view.movement.as_ref())
        else {
            return Point::from((0, 0));
        };
        let geometry = if scene {
            movement.scene_geometry()
        } else {
            movement.accepted_geometry()
        };
        Point::from((
            geometry
                .outer
                .location
                .0
                .saturating_sub(movement.target.outer.location.0),
            geometry
                .outer
                .location
                .1
                .saturating_sub(movement.target.outer.location.1),
        ))
    }

    pub(super) fn movement_damage(&self, id: ViewId) -> Option<SceneDamage> {
        let view = self.views.iter().find(|view| view.id() == id)?;
        view.movement
            .as_ref()?
            .damage(self.presented_is_special(id))
    }

    fn prune_movement_batch(&mut self) {
        self.movement_batch.members.retain(|id| {
            self.views
                .iter()
                .find(|view| view.id() == *id)
                .is_some_and(|view| view.movement.is_some())
        });
        if self.movement_batch.members.is_empty() {
            self.movement_batch = MovementBatch::default();
        }
    }
}

fn interpolate_geometry(
    source: MoveGeometry,
    target: MoveGeometry,
    progress: f64,
) -> Result<MoveGeometry, crate::animation::GeometryError> {
    let x = interpolate_i32(source.outer.location.0, target.outer.location.0, progress)?;
    let y = interpolate_i32(source.outer.location.1, target.outer.location.1, progress)?;
    let offset = Point::from((
        x.saturating_sub(source.outer.location.0),
        y.saturating_sub(source.outer.location.1),
    ));
    Ok(source.translated(offset))
}

fn translation(source: LayoutRect, target: LayoutRect) -> (i32, i32) {
    (
        target.location.0.saturating_sub(source.location.0),
        target.location.1.saturating_sub(source.location.1),
    )
}

fn translated(rect: LayoutRect, offset: Point<i32, Logical>) -> LayoutRect {
    LayoutRect::new(
        (
            rect.location.0.saturating_add(offset.x),
            rect.location.1.saturating_add(offset.y),
        ),
        rect.size,
    )
}

fn union(first: LayoutRect, second: LayoutRect, expansion: i32) -> Rectangle<i32, Logical> {
    let left = first
        .location
        .0
        .min(second.location.0)
        .saturating_sub(expansion);
    let top = first
        .location
        .1
        .min(second.location.1)
        .saturating_sub(expansion);
    let right = first
        .location
        .0
        .saturating_add(first.size.0)
        .max(second.location.0.saturating_add(second.size.0))
        .saturating_add(expansion);
    let bottom = first
        .location
        .1
        .saturating_add(first.size.1)
        .max(second.location.1.saturating_add(second.size.1))
        .saturating_add(expansion);
    Rectangle::new(
        (left, top).into(),
        (right.saturating_sub(left), bottom.saturating_sub(top)).into(),
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{MoveGeometry, WindowMovement};
    use crate::{animation::TransitionGeneration, layout::LayoutRect};

    fn spec() -> sweets_config::AnimationSpec {
        let source = b"sweets.animations({ enabled = true, window_move = { duration = 100, curve = { 0, 0, 1, 1 } } })";
        sweets_config::load_source(std::path::Path::new("/test/move.lua"), source)
            .expect("valid animation config")
            .animations()
            .window_move()
    }

    #[test]
    fn first_accepted_sample_is_exact_source_then_progresses_to_exact_target() {
        let source = MoveGeometry {
            outer: LayoutRect::new((0, 10), (100, 80)),
            content: LayoutRect::new((2, 12), (96, 76)),
        };
        let target = MoveGeometry {
            outer: LayoutRect::new((200, 110), (100, 80)),
            content: LayoutRect::new((202, 112), (96, 76)),
        };
        let mut movement = WindowMovement::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            source,
            target,
            spec(),
        );
        movement.prepare(Duration::from_millis(20));
        assert_eq!(movement.scene_geometry(), source);
        assert!(!movement.accept());

        movement.prepare(Duration::from_millis(70));
        assert_eq!(movement.scene_geometry().outer.location, (100, 60));
        assert!(!movement.accept());

        movement.prepare(Duration::from_millis(120));
        assert_eq!(movement.scene_geometry(), target);
        assert!(movement.accept());
    }

    #[test]
    fn damage_covers_prior_and_proposed_geometry_with_effect_margin() {
        let source = MoveGeometry {
            outer: LayoutRect::new((200, 200), (100, 80)),
            content: LayoutRect::new((202, 202), (96, 76)),
        };
        let target = MoveGeometry {
            outer: LayoutRect::new((500, 200), (100, 80)),
            content: LayoutRect::new((502, 202), (96, 76)),
        };
        let mut movement = WindowMovement::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            source,
            target,
            spec(),
        );
        movement.prepare(Duration::ZERO);
        movement.accept();
        movement.prepare(Duration::from_millis(50));
        let damage = movement.damage(false).expect("prepared movement damage");
        assert_eq!(damage.geometry.loc, (50, 50).into());
        assert_eq!(damage.geometry.size, (550, 380).into());
    }

    #[test]
    fn interruption_uses_the_last_accepted_geometry_as_its_exact_first_frame() {
        let source = MoveGeometry {
            outer: LayoutRect::new((0, 0), (100, 80)),
            content: LayoutRect::new((2, 2), (96, 76)),
        };
        let first_target = source.translated((200, 0).into());
        let mut first = WindowMovement::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            source,
            first_target,
            spec(),
        );
        first.prepare(Duration::ZERO);
        first.accept();
        first.prepare(Duration::from_millis(40));
        first.accept();
        let accepted = first.accepted_geometry();

        let reverse_target = source.translated((-100, 0).into());
        let mut interrupted = WindowMovement::new(
            TransitionGeneration::FIRST.next(),
            "test".to_owned(),
            accepted,
            reverse_target,
            spec(),
        );
        interrupted.prepare(Duration::from_millis(41));

        assert_eq!(interrupted.scene_geometry(), accepted);
        assert_eq!(interrupted.accepted_geometry(), accepted);
    }
}
