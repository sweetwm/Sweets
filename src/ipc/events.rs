use std::num::NonZeroU64;

use sweets_ipc::{
    ConfigEvent, ConfigSnapshot, Event, EventKind, FocusEvent, InputEvent, InputId, InputSnapshot,
    LockEvent, OutputEvent, OutputId, OutputSnapshot, PROTOCOL_VERSION, WindowEvent, WindowId,
    WorkspaceEvent, WorkspaceLocation, WorkspaceSnapshot,
};

use crate::layout::LayoutRect;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ObservedState {
    pub(crate) focus: Option<WindowId>,
    pub(crate) windows: Vec<ObservedWindow>,
    pub(crate) workspaces: Vec<WorkspaceSnapshot>,
    pub(crate) outputs: Vec<OutputSnapshot>,
    pub(crate) inputs: Vec<InputSnapshot>,
    pub(crate) config: ConfigSnapshot,
    pub(crate) locked: bool,
    pub(crate) shutdown_requested: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ObservedWindow {
    pub(crate) id: WindowId,
    pub(crate) workspace: WorkspaceLocation,
    pub(crate) output: Option<OutputId>,
    pub(crate) floating: bool,
    pub(crate) maximized: bool,
    pub(crate) minimized: bool,
    pub(crate) fullscreen: bool,
    pub(crate) urgent: bool,
    pub(crate) target: Option<LayoutRect>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ObservationFailureTransition {
    Entered,
    Continued,
}

#[derive(Default)]
pub(super) struct EventTracker {
    previous: Option<ObservedState>,
    sequence: u64,
    shutdown_sent: bool,
    failed_observations: Option<NonZeroU64>,
}

impl EventTracker {
    pub(super) fn sequence(&self) -> u64 {
        self.sequence
    }

    pub(super) fn break_observation(&mut self) {
        self.previous = None;
        self.failed_observations = None;
        self.sequence = self.sequence.wrapping_add(1).max(1);
    }

    pub(super) fn seed(&mut self, current: ObservedState) {
        self.previous = Some(current);
        self.failed_observations = None;
    }

    pub(super) fn note_observation_failure(&mut self) -> ObservationFailureTransition {
        let transition = if self.failed_observations.is_some() {
            ObservationFailureTransition::Continued
        } else {
            ObservationFailureTransition::Entered
        };
        let failures = self
            .failed_observations
            .map_or(1, |failures| failures.get().saturating_add(1));
        self.failed_observations = NonZeroU64::new(failures);
        transition
    }

    pub(super) fn finish_observation_recovery(&mut self) -> Option<NonZeroU64> {
        self.failed_observations.take()
    }

    pub(super) fn observe(&mut self, current: ObservedState) -> Vec<Event> {
        let Some(previous) = self.previous.replace(current.clone()) else {
            return if current.shutdown_requested {
                self.shutdown_event().into_iter().collect()
            } else {
                Vec::new()
            };
        };
        let mut kinds = Vec::with_capacity(8);
        if previous.focus != current.focus {
            kinds.push(EventKind::Focus(FocusEvent {
                focused: current.focus,
            }));
        }
        if previous.windows != current.windows {
            kinds.push(EventKind::Window(WindowEvent {
                windows: current.windows.iter().map(|window| window.id).collect(),
            }));
        }
        if previous.workspaces != current.workspaces {
            kinds.push(EventKind::Workspace(WorkspaceEvent {
                active: current
                    .workspaces
                    .iter()
                    .filter(|workspace| workspace.active)
                    .map(|workspace| workspace.id)
                    .collect(),
            }));
        }
        if previous.outputs != current.outputs {
            kinds.push(EventKind::Output(OutputEvent {
                outputs: current
                    .outputs
                    .iter()
                    .map(|output| output.id.clone())
                    .collect(),
            }));
        }
        if previous.inputs != current.inputs {
            kinds.push(EventKind::Input(InputEvent {
                inputs: current
                    .inputs
                    .iter()
                    .map(|input| InputId(input.id.0.clone()))
                    .collect(),
            }));
        }
        if previous.config != current.config {
            kinds.push(config_event(&current.config));
        }
        if previous.locked != current.locked {
            kinds.push(EventKind::Lock(LockEvent {
                active: current.locked,
            }));
        }
        if !previous.shutdown_requested && current.shutdown_requested {
            self.shutdown_sent = true;
            kinds.push(EventKind::Shutdown);
        }
        kinds.into_iter().map(|kind| self.next(kind)).collect()
    }

    pub(super) fn shutdown_event(&mut self) -> Option<Event> {
        if self.shutdown_sent {
            return None;
        }
        self.shutdown_sent = true;
        Some(self.next(EventKind::Shutdown))
    }

    fn next(&mut self, event: EventKind) -> Event {
        self.sequence = self.sequence.wrapping_add(1).max(1);
        Event {
            version: PROTOCOL_VERSION,
            sequence: self.sequence,
            event,
        }
    }
}

fn config_event(config: &ConfigSnapshot) -> EventKind {
    EventKind::Config(ConfigEvent {
        generation: config.generation,
        reload_pending: config.reload_pending,
        failed: config.last_error.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use sweets_ipc::{
        ConfigOrigin, ConfigSnapshot, EventKind, LayoutKind, MasterPosition, WindowId, WorkspaceId,
        WorkspaceLocation, WorkspaceSnapshot,
    };

    use super::{EventTracker, ObservationFailureTransition, ObservedState, ObservedWindow};

    #[test]
    fn observation_coalesces_categories_and_ignores_unobserved_metadata() {
        let mut tracker = EventTracker::default();
        let baseline = observed();
        assert!(tracker.observe(baseline.clone()).is_empty());

        let mut changed = baseline;
        changed.focus = Some(WindowId(2));
        changed.windows[0].maximized = true;
        changed.workspaces[0].active = false;
        changed.workspaces[1].active = true;
        let events = tracker.observe(changed);
        assert_eq!(events.len(), 3);
        assert!(matches!(events[0].event, EventKind::Focus(_)));
        assert!(matches!(events[1].event, EventKind::Window(_)));
        assert!(matches!(events[2].event, EventKind::Workspace(_)));
        assert_eq!(events[0].sequence, 1);
        assert_eq!(events[2].sequence, 3);
    }

    #[test]
    fn tiled_target_change_emits_one_window_event() {
        let mut tracker = EventTracker::default();
        let baseline = observed();
        tracker.seed(baseline.clone());

        let mut changed = baseline;
        changed.windows[0].target = Some(crate::layout::LayoutRect::new((100, 0), (100, 100)));
        let events = tracker.observe(changed);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].event, EventKind::Window(_)));
    }

    #[test]
    fn layout_state_change_emits_one_workspace_event() {
        let mut tracker = EventTracker::default();
        let baseline = observed();
        tracker.seed(baseline.clone());

        let mut changed = baseline;
        changed.workspaces[0].layout = LayoutKind::Grid;
        let events = tracker.observe(changed);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].event, EventKind::Workspace(_)));
    }

    #[test]
    fn observation_break_reserves_a_sequence_gap() {
        let mut tracker = EventTracker::default();
        let baseline = observed();
        tracker.seed(baseline.clone());

        tracker.break_observation();
        assert_eq!(tracker.sequence(), 1);
        assert!(tracker.observe(baseline.clone()).is_empty());

        let mut changed = baseline;
        changed.focus = Some(WindowId(2));
        let events = tracker.observe(changed);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].sequence, 2);
    }

    #[test]
    fn observation_failure_reports_transitions_and_resets_at_lifecycle_boundaries() {
        let mut tracker = EventTracker::default();

        assert_eq!(
            tracker.note_observation_failure(),
            ObservationFailureTransition::Entered
        );
        assert_eq!(
            tracker.note_observation_failure(),
            ObservationFailureTransition::Continued
        );
        assert_eq!(
            tracker
                .finish_observation_recovery()
                .map(std::num::NonZeroU64::get),
            Some(2)
        );
        assert_eq!(tracker.finish_observation_recovery(), None);

        tracker.note_observation_failure();
        tracker.seed(observed());
        assert_eq!(tracker.finish_observation_recovery(), None);

        tracker.note_observation_failure();
        tracker.break_observation();
        assert_eq!(tracker.finish_observation_recovery(), None);
    }

    fn observed() -> ObservedState {
        ObservedState {
            focus: Some(WindowId(1)),
            windows: vec![ObservedWindow {
                id: WindowId(1),
                workspace: WorkspaceLocation::Numbered(WorkspaceId(1)),
                output: None,
                floating: false,
                maximized: false,
                minimized: false,
                fullscreen: false,
                urgent: false,
                target: Some(crate::layout::LayoutRect::new((0, 0), (100, 100))),
            }],
            workspaces: vec![
                WorkspaceSnapshot {
                    id: WorkspaceId(1),
                    output: None,
                    active: true,
                    layout: LayoutKind::Tile,
                    master_position: MasterPosition::Left,
                },
                WorkspaceSnapshot {
                    id: WorkspaceId(2),
                    output: None,
                    active: false,
                    layout: LayoutKind::Tile,
                    master_position: MasterPosition::Left,
                },
            ],
            outputs: Vec::new(),
            inputs: Vec::new(),
            config: ConfigSnapshot {
                path: String::new(),
                origin: ConfigOrigin::MissingDefaults,
                generation: 0,
                reload_pending: false,
                last_error: None,
                rule_count: 0,
                window_rules_changed: false,
                visible_desktop_changed: false,
            },
            locked: false,
            shutdown_requested: false,
        }
    }
}
