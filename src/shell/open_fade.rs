use std::time::Duration;

use smithay::backend::renderer::{element::Id, utils::CommitCounter};

use crate::{
    animation::{AnimationFrameSample, Timeline, TransitionGeneration},
    desktop::ViewId,
    layout::LayoutRect,
};

use super::{ShellState, hit_test::SceneDamage};

#[derive(Clone, Copy, Debug)]
struct PendingOpenSample {
    frame: AnimationFrameSample,
    fade: f32,
    endpoint: bool,
}

#[derive(Clone, Copy, Debug)]
enum OpenPhase {
    Source,
    Running(Timeline),
}

pub(super) struct WindowOpenFade {
    generation: TransitionGeneration,
    output_name: String,
    outer: LayoutRect,
    content: LayoutRect,
    accepted_fade: f32,
    pending: Option<PendingOpenSample>,
    phase: OpenPhase,
    spec: sweets_config::AnimationSpec,
    damage_id: Id,
    damage_commit: CommitCounter,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct OpenFadeSceneSample {
    pub(super) generation: TransitionGeneration,
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
    pub(super) fade: f32,
}

impl WindowOpenFade {
    pub(super) fn generation(&self) -> TransitionGeneration {
        self.generation
    }

    pub(super) fn output_name(&self) -> &str {
        &self.output_name
    }

    fn new(
        generation: TransitionGeneration,
        output_name: String,
        outer: LayoutRect,
        content: LayoutRect,
        spec: sweets_config::AnimationSpec,
    ) -> Self {
        Self {
            generation,
            output_name,
            outer,
            content,
            accepted_fade: 0.0,
            pending: None,
            phase: OpenPhase::Source,
            spec,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
        }
    }

    fn prepare(&mut self, sampled_at: Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (fade, endpoint) = match self.phase {
            OpenPhase::Source => (0.0, false),
            OpenPhase::Running(timeline) => (
                timeline.bounded_progress(sampled_at) as f32,
                timeline.is_done(sampled_at),
            ),
        };
        self.damage_commit.increment();
        self.pending = Some(PendingOpenSample {
            frame: AnimationFrameSample::new(self.generation, sampled_at),
            fade: fade.clamp(0.0, 1.0),
            endpoint,
        });
        true
    }

    fn accept(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        if pending.frame.generation() != self.generation {
            return false;
        }
        self.accepted_fade = pending.fade;
        match self.phase {
            OpenPhase::Source => {
                let timeline =
                    Timeline::from_config(true, 0.0, 1.0, pending.frame.sampled_at(), self.spec)
                        .ok()
                        .flatten();
                if let Some(timeline) = timeline {
                    self.phase = OpenPhase::Running(timeline);
                    false
                } else {
                    self.accepted_fade = 1.0;
                    true
                }
            }
            OpenPhase::Running(_) if pending.endpoint => {
                self.accepted_fade = 1.0;
                true
            }
            OpenPhase::Running(_) => false,
        }
    }

    fn scene_sample(&self) -> OpenFadeSceneSample {
        OpenFadeSceneSample {
            generation: self.generation,
            outer: self.outer,
            content: self.content,
            fade: self
                .pending
                .map_or(self.accepted_fade, |sample| sample.fade),
        }
    }

    fn accepted_fade(&self) -> f32 {
        self.accepted_fade
    }

    fn damage(&self, special: bool) -> Option<SceneDamage> {
        self.pending?;
        Some(SceneDamage {
            id: self.damage_id.clone(),
            commit: self.damage_commit,
            geometry: expanded(self.outer, crate::rendering::MAX_EXPANDED_RADIUS),
            output_name: self.output_name.clone(),
            exclusive_output: false,
            special,
        })
    }
}

impl ShellState {
    pub(super) fn mark_initial_open_fade(&mut self, id: ViewId) {
        let spec = self.animations.window_open();
        let eligible = self.animations.enabled()
            && spec.enabled()
            && !spec.duration().is_zero()
            && self.desktop.is_visible(id);
        if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
            view.pending_open_fade = eligible;
        }
    }

    /// Begins every newly-visible first map at the held-presentation handoff.
    /// The return value admits a topology relayout only when the membership
    /// change consists exclusively of these opening views
    pub(super) fn begin_ready_open_fades(
        &mut self,
        source_order: &[ViewId],
        target_order: &[ViewId],
        covering_ready: bool,
    ) -> bool {
        let added = target_order
            .iter()
            .copied()
            .filter(|id| !source_order.contains(id))
            .collect::<Vec<_>>();
        let pending = self
            .views
            .iter()
            .filter(|view| view.pending_open_fade)
            .map(|view| view.id())
            .collect::<Vec<_>>();
        let coordinated =
            coordinated_open_membership(source_order, target_order, &pending, covering_ready);

        let spec = self.animations.window_open();
        let enabled = coordinated
            && self.animations.enabled()
            && spec.enabled()
            && !spec.duration().is_zero();
        for view in &mut self.views {
            view.pending_open_fade = false;
        }
        if !enabled {
            return false;
        }

        let mut started = 0usize;
        for id in &added {
            let Some((outer, content, output_name)) = self.views.iter().find_map(|view| {
                (view.id() == *id).then(|| {
                    Some((
                        view.presented_target()?.0,
                        view.presented_target()?.1,
                        view.presented_output_name()?.to_owned(),
                    ))
                })?
            }) else {
                continue;
            };
            if !positive(outer)
                || !positive(content)
                || !self.desktop.is_visible(*id)
                || self.desktop.output_name_for_view(*id) != Some(output_name.as_str())
            {
                continue;
            }
            let generation = self.next_open_generation;
            self.next_open_generation = self.next_open_generation.next();
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == *id) {
                view.open_fade = Some(WindowOpenFade::new(
                    generation,
                    output_name,
                    outer,
                    content,
                    spec,
                ));
                started += 1;
            }
        }
        started == added.len()
    }

    pub(crate) fn prepare_window_open_frame(
        &mut self,
        output_name: &str,
        sampled_at: Duration,
    ) -> bool {
        let invalid = self
            .views
            .iter()
            .filter_map(|view| {
                let open = view.open_fade.as_ref()?;
                if open.output_name != output_name {
                    return None;
                }
                let visible = self.desktop.is_visible(view.id());
                let desktop_output = self.desktop.output_name_for_view(view.id());
                let presented = self.presented_target(view.id());
                let expected = Some((open.outer, open.content));
                let invalid =
                    !visible || desktop_output != Some(output_name) || presented != expected;
                invalid.then_some(view.id())
            })
            .collect::<Vec<_>>();
        for id in invalid {
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.open_fade = None;
            }
        }
        let mut prepared = false;
        for view in &mut self.views {
            if let Some(open) = &mut view.open_fade
                && open.output_name == output_name
            {
                prepared |= open.prepare(sampled_at);
            }
        }
        prepared
    }

    pub(crate) fn accept_window_open_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.views.iter().any(|view| {
            view.open_fade
                .as_ref()
                .is_some_and(|open| open.output_name == output_name && open.pending.is_some())
        });
        let completed = self
            .views
            .iter_mut()
            .filter_map(|view| {
                let open = view.open_fade.as_mut()?;
                (open.output_name == output_name && open.accept()).then_some(view.id())
            })
            .collect::<Vec<_>>();
        for id in completed {
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.open_fade = None;
            }
        }
        accepted
    }

    pub(crate) fn window_open_paces_output(&self, output_name: &str) -> bool {
        self.views.iter().any(|view| {
            view.open_fade
                .as_ref()
                .is_some_and(|open| open.output_name == output_name)
        })
    }

    pub(crate) fn settle_window_open_fades(&mut self) -> bool {
        let changed = self
            .views
            .iter()
            .any(|view| view.pending_open_fade || view.open_fade.is_some());
        for view in &mut self.views {
            view.pending_open_fade = false;
            view.open_fade = None;
        }
        changed
    }

    pub(super) fn open_fade_scene_sample(&self, id: ViewId) -> Option<OpenFadeSceneSample> {
        self.views
            .iter()
            .find(|view| view.id() == id)?
            .open_fade
            .as_ref()
            .map(WindowOpenFade::scene_sample)
    }

    pub(super) fn open_fade_damage(&self, id: ViewId) -> Option<SceneDamage> {
        let view = self.views.iter().find(|view| view.id() == id)?;
        view.open_fade
            .as_ref()?
            .damage(self.presented_is_special(id))
    }

    pub(super) fn take_open_fade_for_close(&mut self, id: ViewId) -> f32 {
        let Some(view) = self.views.iter_mut().find(|view| view.id() == id) else {
            return 1.0;
        };
        view.pending_open_fade = false;
        view.open_fade
            .take()
            .map_or(1.0, |open| open.accepted_fade())
    }
}

fn positive(rect: LayoutRect) -> bool {
    rect.size.0 > 0 && rect.size.1 > 0
}

fn coordinated_open_membership(
    source: &[ViewId],
    target: &[ViewId],
    pending: &[ViewId],
    covering_ready: bool,
) -> bool {
    covering_ready
        && source.iter().all(|id| target.contains(id))
        && target.iter().any(|id| !source.contains(id))
        && target
            .iter()
            .filter(|id| !source.contains(id))
            .all(|id| pending.contains(id))
}

pub(super) fn expanded(
    rect: LayoutRect,
    amount: i32,
) -> smithay::utils::Rectangle<i32, smithay::utils::Logical> {
    smithay::utils::Rectangle::new(
        (
            rect.location.0.saturating_sub(amount),
            rect.location.1.saturating_sub(amount),
        )
            .into(),
        (
            rect.size.0.saturating_add(amount.saturating_mul(2)),
            rect.size.1.saturating_add(amount.saturating_mul(2)),
        )
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::{WindowOpenFade, coordinated_open_membership};
    use crate::{animation::TransitionGeneration, desktop::ViewId, layout::LayoutRect};
    use std::time::Duration;

    fn spec() -> sweets_config::AnimationSpec {
        sweets_config::load_source(
            std::path::Path::new("/test/open.lua"),
            b"sweets.animations({ window_open = { duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
        .expect("valid animation config")
        .animations()
        .window_open()
    }

    #[test]
    fn first_accepted_frame_is_invisible_then_reaches_exact_endpoint() {
        let mut open = WindowOpenFade::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            LayoutRect::new((10, 20), (100, 80)),
            LayoutRect::new((12, 22), (96, 76)),
            spec(),
        );
        assert!(open.prepare(Duration::ZERO));
        assert_eq!(open.scene_sample().fade, 0.0);
        assert!(!open.accept());
        assert!(open.prepare(Duration::from_millis(50)));
        assert!((open.scene_sample().fade - 0.5).abs() < f32::EPSILON);
        assert!(!open.accept());
        assert!(open.prepare(Duration::from_millis(100)));
        assert_eq!(open.scene_sample().fade, 1.0);
        assert!(open.accept());
    }

    #[test]
    fn topology_admission_requires_only_ready_first_map_additions() {
        let first = ViewId::for_test(1);
        let second = ViewId::for_test(2);
        let third = ViewId::for_test(3);
        assert!(coordinated_open_membership(
            &[first],
            &[second, first],
            &[second],
            true,
        ));
        assert!(!coordinated_open_membership(
            &[first],
            &[second, first],
            &[second],
            false,
        ));
        assert!(!coordinated_open_membership(
            &[first],
            &[second, first],
            &[third],
            true,
        ));
        assert!(!coordinated_open_membership(
            &[first, third],
            &[second, first],
            &[second],
            true,
        ));
    }
}
