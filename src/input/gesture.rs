use std::collections::VecDeque;

use smithay::utils::{Logical, Point};
use sweets_config::{
    BindingAction, BindingModifiers, GestureAction, GestureBinding, GestureConfig,
    GestureDirection, GestureSettings,
};

const DIRECTION_LOCK_DISTANCE: f64 = 16.0;
const SPEED_HISTORY_MILLIS: u32 = 150;

#[derive(Clone, Debug)]
pub(crate) enum GestureUpdate {
    None,
    /// recognition found no declaration. Deliver the delayed complete prefix
    Forward {
        fingers: u32,
        begin_time: u32,
        delta: Point<f64, Logical>,
    },
    Owned {
        binding: GestureBinding,
        direction: GestureDirection,
        newly_locked: bool,
        distance: f64,
        progress: f64,
        settings: GestureSettings,
    },
}

#[derive(Clone, Debug)]
pub(crate) enum GestureEnd {
    None,
    Forward {
        fingers: u32,
        begin_time: u32,
    },
    Owned {
        binding: GestureBinding,
        progress: f64,
        velocity: f64,
        settings: GestureSettings,
        cancelled: bool,
    },
}

struct Sequence {
    fingers: u32,
    begin_time: u32,
    cumulative: Point<f64, Logical>,
    candidates: Vec<GestureBinding>,
    locked: Option<GestureBinding>,
    locked_direction: Option<GestureDirection>,
    history: VecDeque<Sample>,
    settings: GestureSettings,
}

#[derive(Clone, Copy)]
struct Sample {
    time: u32,
    x: f64,
    y: f64,
}

pub(super) struct SwipeRecognizer {
    config: GestureConfig,
    sequence: Option<Sequence>,
}

impl SwipeRecognizer {
    pub(super) fn new(config: &GestureConfig) -> Self {
        Self {
            config: config.clone(),
            sequence: None,
        }
    }

    pub(super) fn replace_config(&mut self, config: &GestureConfig) {
        self.config = config.clone();
    }

    /// whether the running swipe holds, or could still lock onto, a named mode's position
    pub(super) fn may_enter_mode(&self) -> bool {
        self.sequence.as_ref().is_some_and(|sequence| {
            let bindings = match &sequence.locked {
                Some(binding) => std::slice::from_ref(binding),
                None => &sequence.candidates,
            };
            bindings.iter().any(|binding| {
                matches!(binding.action(), GestureAction::Discrete(action)
                if action.members().iter().any(|action| {
                    matches!(action, BindingAction::SetMode(index) if !index.is_default())
                }))
            })
        })
    }

    /// takes sequence only when at least one declaration can still match
    pub(super) fn begin(&mut self, fingers: u32, modifiers: BindingModifiers, time: u32) -> bool {
        self.sequence = None;
        let candidates = self
            .config
            .bindings()
            .iter()
            .filter(|binding| {
                u32::from(binding.fingers()) == fingers && binding.modifiers() == modifiers
            })
            .cloned()
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            return false;
        }
        self.sequence = Some(Sequence {
            fingers,
            begin_time: time,
            cumulative: (0.0, 0.0).into(),
            candidates,
            locked: None,
            locked_direction: None,
            history: VecDeque::from([Sample {
                time,
                x: 0.0,
                y: 0.0,
            }]),
            settings: self.config.settings(),
        });
        true
    }

    pub(super) fn update(&mut self, delta: Point<f64, Logical>, time: u32) -> GestureUpdate {
        let Some(sequence) = self.sequence.as_mut() else {
            return GestureUpdate::None;
        };
        if !delta.x.is_finite() || !delta.y.is_finite() {
            return GestureUpdate::None;
        }
        sequence.cumulative += delta;
        sequence.history.push_back(Sample {
            time,
            x: sequence.cumulative.x,
            y: sequence.cumulative.y,
        });
        trim_history(&mut sequence.history, time);
        let newly_locked = sequence.locked.is_none();
        if newly_locked {
            if sequence.cumulative.x * sequence.cumulative.x
                + sequence.cumulative.y * sequence.cumulative.y
                < DIRECTION_LOCK_DISTANCE * DIRECTION_LOCK_DISTANCE
            {
                return GestureUpdate::None;
            }
            let direction = cardinal(sequence.cumulative);
            sequence.locked = sequence
                .candidates
                .iter()
                .find(|binding| binding.direction() == direction)
                .or_else(|| {
                    sequence
                        .candidates
                        .iter()
                        .find(|binding| binding.direction().matches(direction))
                })
                .cloned();
            sequence.locked_direction = sequence.locked.as_ref().map(|_| direction);
            if sequence.locked.is_none() {
                let sequence = self.sequence.take().expect("sequence exists");
                return GestureUpdate::Forward {
                    fingers: sequence.fingers,
                    begin_time: sequence.begin_time,
                    delta: sequence.cumulative,
                };
            }
        }
        let binding = sequence.locked.clone().expect("direction is locked");
        let direction = sequence
            .locked_direction
            .expect("cardinal direction is locked");
        let distance = directed_distance(sequence.cumulative, direction);
        GestureUpdate::Owned {
            binding,
            direction,
            newly_locked,
            distance,
            progress: (distance / sequence.settings.swipe_distance()).clamp(0.0, 1.0),
            settings: sequence.settings,
        }
    }

    pub(super) fn end(&mut self, cancelled: bool, time: u32) -> GestureEnd {
        let Some(mut sequence) = self.sequence.take() else {
            return GestureEnd::None;
        };
        let Some(binding) = sequence.locked else {
            return GestureEnd::Forward {
                fingers: sequence.fingers,
                begin_time: sequence.begin_time,
            };
        };
        let direction = sequence
            .locked_direction
            .expect("cardinal direction is locked");
        sequence.history.push_back(Sample {
            time,
            x: sequence.cumulative.x,
            y: sequence.cumulative.y,
        });
        trim_history(&mut sequence.history, time);
        let distance = directed_distance(sequence.cumulative, direction);
        GestureEnd::Owned {
            progress: (distance / sequence.settings.swipe_distance()).clamp(0.0, 1.0),
            velocity: directed_velocity(&sequence.history, direction),
            binding,
            settings: sequence.settings,
            cancelled,
        }
    }
}

fn trim_history(history: &mut VecDeque<Sample>, time: u32) {
    while history
        .front()
        .is_some_and(|sample| time.wrapping_sub(sample.time) > SPEED_HISTORY_MILLIS)
    {
        history.pop_front();
    }
}

fn cardinal(delta: Point<f64, Logical>) -> GestureDirection {
    if delta.x.abs() > delta.y.abs() {
        if delta.x < 0.0 {
            GestureDirection::Left
        } else {
            GestureDirection::Right
        }
    } else if delta.y < 0.0 {
        GestureDirection::Up
    } else {
        GestureDirection::Down
    }
}

fn directed_distance(delta: Point<f64, Logical>, direction: GestureDirection) -> f64 {
    match direction {
        GestureDirection::Horizontal => delta.x,
        GestureDirection::Vertical => delta.y,
        GestureDirection::Left => -delta.x,
        GestureDirection::Right => delta.x,
        GestureDirection::Up => -delta.y,
        GestureDirection::Down => delta.y,
    }
}

fn directed_velocity(history: &VecDeque<Sample>, direction: GestureDirection) -> f64 {
    let (Some(first), Some(last)) = (history.front(), history.back()) else {
        return 0.0;
    };
    let elapsed = last.time.wrapping_sub(first.time);
    if elapsed == 0 {
        return 0.0;
    }
    let delta = (last.x - first.x, last.y - first.y);
    directed_distance(delta.into(), direction) / f64::from(elapsed)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn recognizer(source: &str) -> SwipeRecognizer {
        let config = sweets_config::load_source(Path::new("/test/sweets.lua"), source.as_bytes())
            .expect("gesture config should load");
        SwipeRecognizer::new(config.gestures())
    }

    #[test]
    fn direction_locks_once_and_reversal_preserves_the_binding() {
        let mut swipe = recognizer(
            r#"sweets.gesture({ fingers = 3, direction = "horizontal", action = "workspace" })"#,
        );
        assert!(swipe.begin(3, BindingModifiers::new(false, false, false, false), 0));
        assert!(matches!(
            swipe.update((-10.0, 0.0).into(), 10),
            GestureUpdate::None
        ));
        let GestureUpdate::Owned {
            binding, progress, ..
        } = swipe.update((-200.0, 0.0).into(), 20)
        else {
            panic!("swipe should lock");
        };
        assert_eq!(binding.direction(), GestureDirection::Horizontal);
        assert_eq!(progress, 0.7);
        let GestureUpdate::Owned { progress, .. } = swipe.update((120.0, 0.0).into(), 30) else {
            panic!("reversal should stay owned");
        };
        assert_eq!(progress, 0.3);
    }

    #[test]
    fn exact_direction_wins_and_unbound_direction_is_forwarded_whole() {
        let mut swipe = recognizer(
            r#"
                sweets.gesture({ fingers = 3, direction = "horizontal", action = "workspace" })
                sweets.gesture({ fingers = 3, direction = "left", action = "close" })
            "#,
        );
        assert!(swipe.begin(3, BindingModifiers::new(false, false, false, false), 5));
        let GestureUpdate::Owned { binding, .. } = swipe.update((-20.0, 0.0).into(), 10) else {
            panic!("left swipe should lock");
        };
        assert_eq!(binding.direction(), GestureDirection::Left);

        let mut swipe =
            recognizer(r#"sweets.gesture({ fingers = 3, direction = "left", action = "close" })"#);
        assert!(swipe.begin(3, BindingModifiers::new(false, false, false, false), 5));
        assert!(matches!(
            swipe.update((20.0, 0.0).into(), 10),
            GestureUpdate::Forward { begin_time: 5, .. }
        ));
    }

    #[test]
    fn cancelled_and_short_sequences_report_distinct_ends() {
        let mut swipe =
            recognizer(r#"sweets.gesture({ fingers = 4, direction = "up", action = "close" })"#);
        assert!(swipe.begin(4, BindingModifiers::new(false, false, false, false), 1));
        assert!(matches!(swipe.end(false, 1), GestureEnd::Forward { .. }));
        assert!(swipe.begin(4, BindingModifiers::new(false, false, false, false), 2));
        let _ = swipe.update((0.0, -20.0).into(), 10);
        assert!(matches!(
            swipe.end(true, 10),
            GestureEnd::Owned {
                cancelled: true,
                ..
            }
        ));
    }

    #[test]
    fn active_sequence_keeps_its_policy_across_reload() {
        let mut swipe = recognizer(
            r#"
                sweets.gesture({ fingers = 3, direction = "left", action = "close" })
                sweets.gestures({ swipe_distance = 100, cancel_ratio = 0.25 })
            "#,
        );
        assert!(swipe.begin(3, BindingModifiers::new(false, false, false, false), 0));
        let replacement = sweets_config::load_source(
            Path::new("/test/reloaded.lua"),
            br#"
                sweets.gesture({ fingers = 3, direction = "right", action = "close" })
                sweets.gestures({ swipe_distance = 500, cancel_ratio = 0.9 })
            "#,
        )
        .expect("replacement config should load");
        swipe.replace_config(replacement.gestures());
        let GestureUpdate::Owned {
            progress, settings, ..
        } = swipe.update((-50.0, 0.0).into(), 10)
        else {
            panic!("the opening declaration should still own the swipe");
        };
        assert_eq!(progress, 0.5);
        assert_eq!(settings.cancel_ratio(), 0.25);
    }

    #[test]
    fn reload_makes_only_a_swipe_into_a_moved_mode_stale() {
        const RESIZE: &str =
            r#"sweets.mode("resize", function() sweets.bind("Escape", "mode", "default") end)"#;
        const LAUNCH: &str =
            r#"sweets.mode("launch", function() sweets.bind("Escape", "mode", "default") end)"#;
        let load = |modes: [&str; 2], action: &str| {
            let source = format!(
                "{}\n{}\nsweets.gesture({{ fingers = 3, direction = 'left', {action} }})",
                modes[0], modes[1]
            );
            sweets_config::load_source(Path::new("/test/sweets.lua"), source.as_bytes())
                .expect("mode config should load")
        };
        let mode = "action = 'mode', argument = 'resize'";
        for (action, enters_mode) in [
            (mode, true),
            ("action = 'close'", false),
            ("action = 'workspace'", false),
        ] {
            let mut input = crate::input::InputState::new(&load([RESIZE, LAUNCH], action));
            let same = load([RESIZE, LAUNCH], action);
            let moved = load([LAUNCH, RESIZE], action);
            assert!(!input.swipe_mode_is_stale(&moved), "no swipe is running");
            assert!(input.begin_swipe(3, BindingModifiers::new(false, false, false, false), 0));
            // before and after the direction locks
            for _ in 0..2 {
                assert_eq!(input.swipe_mode_is_stale(&moved), enters_mode, "{action}");
                assert!(!input.swipe_mode_is_stale(&same), "{action}");
                let _ = input.update_swipe((-20.0, 0.0).into(), 10);
            }
        }
    }

    #[test]
    fn speed_is_measured_in_direction_over_the_bounded_tail() {
        let mut swipe = recognizer(
            r#"sweets.gesture({ fingers = 3, direction = "left", action = "workspace" })"#,
        );
        assert!(swipe.begin(3, BindingModifiers::new(false, false, false, false), 0));
        let _ = swipe.update((-20.0, 0.0).into(), 10);
        let _ = swipe.update((-40.0, 0.0).into(), 12);
        let GestureEnd::Owned { velocity, .. } = swipe.end(false, 12) else {
            panic!("swipe should be owned");
        };
        assert_eq!(velocity, 5.0);
    }

    #[test]
    fn resting_before_release_discards_stale_flick_speed() {
        let mut swipe = recognizer(
            r#"sweets.gesture({ fingers = 3, direction = "vertical", action = "overview" })"#,
        );
        assert!(swipe.begin(3, BindingModifiers::new(false, false, false, false), 0));
        let _ = swipe.update((0.0, -30.0).into(), 1);
        let _ = swipe.update((0.0, -30.0).into(), 2);
        let GestureEnd::Owned {
            progress, velocity, ..
        } = swipe.end(false, 1000)
        else {
            panic!("swipe should be owned");
        };
        assert_eq!(progress, 0.2);
        assert_eq!(velocity, 0.0);
    }
}
