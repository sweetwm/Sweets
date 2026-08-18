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
pub(super) struct MoveGeometry {
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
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
    exclusive_output: bool,
    damage_id: Id,
    damage_commit: CommitCounter,
}

impl WindowMovement {
    pub(super) fn new(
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
            exclusive_output: false,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
        }
    }

    pub(super) fn with_exclusive_output(mut self, exclusive_output: bool) -> Self {
        self.exclusive_output = exclusive_output;
        self
    }

    pub(super) fn exclusive_output(&self) -> bool {
        self.exclusive_output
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

    pub(super) fn scene_is_endpoint(&self) -> bool {
        self.pending.is_some_and(|sample| sample.endpoint)
    }

    pub(super) fn is_source_phase(&self) -> bool {
        matches!(self.phase, MovePhase::Source)
    }

    pub(super) fn generation(&self) -> TransitionGeneration {
        self.generation
    }

    pub(super) fn output_name(&self) -> &str {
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
            exclusive_output: self.exclusive_output,
            special,
        })
    }
}

impl ShellState {
    pub(crate) fn replace_animations_config(
        &mut self,
        animations: sweets_config::AnimationsConfig,
    ) -> bool {
        if self.animations == animations {
            return false;
        }
        let previous = self.animations;
        let master_disabled = !animations.enabled();
        let settle = master_disabled || previous.window_move() != animations.window_move();
        let settle_resize =
            master_disabled || previous.window_resize() != animations.window_resize();
        self.animations = animations;
        let settle_open = master_disabled || previous.window_open() != animations.window_open();
        let open_changed = settle_open && self.settle_window_open_fades();
        let settle_close = master_disabled || previous.window_close() != animations.window_close();
        let close_changed = settle_close && self.disable_window_close_fades();
        let settle_minimize =
            master_disabled || previous.window_minimize() != animations.window_minimize();
        let minimize_changed = settle_minimize && self.settle_window_minimize_fades();
        let settle_special =
            master_disabled || previous.special_workspace() != animations.special_workspace();
        let special_changed = settle_special && self.settle_special_workspace_transition();
        let settle_workspace =
            master_disabled || previous.workspace_switch() != animations.workspace_switch();
        let workspace_changed = settle_workspace && self.settle_numbered_workspace_transitions();
        if settle || settle_resize {
            self.settle_window_relayout()
                || open_changed
                || close_changed
                || minimize_changed
                || special_changed
                || workspace_changed
        } else {
            open_changed
                || close_changed
                || minimize_changed
                || special_changed
                || workspace_changed
        }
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
        self.prune_relayout_batch();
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
        self.prune_relayout_batch();
        changed
    }

    pub(super) fn movement_accepted_target(
        &self,
        id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect, &str, bool)> {
        let movement = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .movement
            .as_ref()?;
        let geometry = movement.accepted_geometry();
        Some((
            geometry.outer,
            geometry.content,
            movement.output_name(),
            movement.exclusive_output(),
        ))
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
        assert!(!damage.exclusive_output);

        let mut exclusive = WindowMovement::new(
            TransitionGeneration::FIRST,
            "destination".to_owned(),
            source,
            target,
            spec(),
        )
        .with_exclusive_output(true);
        exclusive.prepare(Duration::ZERO);
        assert!(
            exclusive
                .damage(false)
                .expect("prepared exclusive movement damage")
                .exclusive_output
        );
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
