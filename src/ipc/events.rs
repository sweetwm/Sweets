use std::{collections::BTreeMap, num::NonZeroU64};

use sweets_ipc::{
    ConfigEvent, Event, EventKind, FocusEvent, InputEvent, InputId, InputSnapshot, LayerEvent,
    LayerSnapshot, LockEvent, OutputEvent, OutputId, OutputSnapshot, PROTOCOL_VERSION, WindowEvent,
    WindowId, WindowMetadataEvent, WorkspaceEvent, WorkspaceLocation, WorkspaceSnapshot,
};

use crate::layout::LayoutRect;

/// where the parts of an observation that are costly to rebuild came from.
/// An equal value proves those parts unchanged
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ObservedRevisions {
    pub(crate) desktop: u64,
    pub(crate) outputs: u32,
    pub(crate) inputs: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ObservedState {
    pub(crate) revisions: ObservedRevisions,
    pub(crate) focus: Option<WindowId>,
    pub(crate) windows: Vec<ObservedWindow>,
    pub(crate) metadata: Vec<ObservedWindowMetadata>,
    pub(crate) scratchpads: Vec<sweets_ipc::ScratchpadSnapshot>,
    pub(crate) captures: Vec<sweets_ipc::CaptureSnapshot>,
    pub(crate) layers: Vec<LayerSnapshot>,
    pub(crate) workspaces: Vec<WorkspaceSnapshot>,
    pub(crate) outputs: Vec<OutputSnapshot>,
    pub(crate) inputs: Vec<InputSnapshot>,
    pub(crate) keyboard: sweets_ipc::KeyboardSnapshot,
    pub(crate) status: ObservedStatus,
    pub(crate) config: ConfigEvent,
    pub(crate) locked: bool,
    pub(crate) shutdown_requested: bool,
}

/// the fetchable runtime fields that invalidate status, excluding diagnostics
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ObservedStatus {
    pub(crate) overview: sweets_ipc::OverviewSnapshot,
    pub(crate) gaming_mode: bool,
    pub(crate) selected_output: Option<OutputId>,
    pub(crate) binding_mode: Option<String>,
    pub(crate) shortcuts_inhibited: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ObservedWindow {
    pub(crate) id: WindowId,
    pub(crate) parent: Option<WindowId>,
    pub(crate) toplevel_identifier: Option<String>,
    pub(crate) workspace: WorkspaceLocation,
    pub(crate) output: Option<OutputId>,
    pub(crate) focus_recency: Option<u64>,
    pub(crate) floating: bool,
    pub(crate) scrolling: Option<sweets_ipc::WindowScrollingSnapshot>,
    pub(crate) group: Option<sweets_ipc::WindowGroupSnapshot>,
    pub(crate) pinned: bool,
    pub(crate) maximized: bool,
    pub(crate) minimized: bool,
    pub(crate) fullscreen: bool,
    pub(crate) windowed_fullscreen: bool,
    pub(crate) urgent: bool,
    pub(crate) unresponsive: bool,
    pub(crate) keep_awake: bool,
    pub(crate) target: Option<LayoutRect>,
}

/// one mapped window's descriptive metadata as a consumer can observe it
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ObservedWindowMetadata {
    pub(crate) id: WindowId,
    pub(crate) title: Option<String>,
    pub(crate) app_id: Option<String>,
    pub(crate) class: Option<String>,
    pub(crate) instance: Option<String>,
    pub(crate) icon: Option<u64>,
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

    /// the last observation, unless a failure since then still has to be
    /// reported as recovered
    pub(super) fn settled_observation(&self) -> Option<&ObservedState> {
        self.previous
            .as_ref()
            .filter(|_| self.failed_observations.is_none())
    }

    pub(super) fn break_observation(&mut self) {
        self.previous = None;
        self.failed_observations = None;
        self.sequence = self.sequence.wrapping_add(1).max(1);
    }

    pub(super) fn reserve_gap(&mut self) -> u64 {
        self.sequence = self.sequence.wrapping_add(1).max(1);
        self.sequence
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
        let Some(previous) = self.previous.take() else {
            let shutdown_requested = current.shutdown_requested;
            self.previous = Some(current);
            return if shutdown_requested {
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
        if previous.scratchpads != current.scratchpads {
            kinds.push(EventKind::Scratchpad);
        }
        if previous.captures != current.captures {
            kinds.push(EventKind::Capture);
        }
        if previous.metadata != current.metadata {
            let windows = changed_metadata(&previous.metadata, &current.metadata);
            if !windows.is_empty() {
                kinds.push(EventKind::WindowMetadata(WindowMetadataEvent { windows }));
            }
        }
        let layers = changed_layers(&previous.layers, &current.layers);
        if !layers.is_empty() {
            kinds.push(EventKind::Layer(LayerEvent { layers }));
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
        if previous.keyboard != current.keyboard {
            kinds.push(EventKind::Keyboard);
        }
        if previous.status != current.status {
            kinds.push(EventKind::Status);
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
        self.previous = Some(current);
        kinds.into_iter().map(|kind| self.next(kind)).collect()
    }

    pub(super) fn shutdown_event(&mut self) -> Option<Event> {
        if self.shutdown_sent {
            return None;
        }
        self.shutdown_sent = true;
        Some(self.next(EventKind::Shutdown))
    }

    pub(super) fn next(&mut self, event: EventKind) -> Event {
        self.sequence = self.sequence.wrapping_add(1).max(1);
        Event {
            version: PROTOCOL_VERSION,
            sequence: self.sequence,
            event,
        }
    }
}

/// only a window observed on both sides can have *changed* its metadata; an
/// arrival or a departure is the `window` event's subject. Matching by ID keeps
/// that comparison correct when the observed order moves under a removal
fn changed_metadata(
    previous: &[ObservedWindowMetadata],
    current: &[ObservedWindowMetadata],
) -> Vec<WindowId> {
    current
        .iter()
        .filter(|window| {
            previous
                .iter()
                .find(|earlier| earlier.id == window.id)
                .is_some_and(|earlier| earlier != *window)
        })
        .map(|window| window.id)
        .collect()
}

fn changed_layers(
    previous: &[LayerSnapshot],
    current: &[LayerSnapshot],
) -> Vec<sweets_ipc::LayerId> {
    if previous == current {
        return Vec::new();
    }
    let mut layers = BTreeMap::new();
    for layer in previous {
        layers.insert(layer.id.0, (Some(layer), None));
    }
    for layer in current {
        layers.entry(layer.id.0).or_default().1 = Some(layer);
    }
    layers
        .into_iter()
        .filter(|(_, (before, after))| before != after)
        .map(|(id, _)| sweets_ipc::LayerId(id))
        .collect()
}

fn config_event(config: &ConfigEvent) -> EventKind {
    EventKind::Config(*config)
}

#[cfg(test)]
mod tests {
    use sweets_ipc::{
        ConfigEvent, EventKind, LayoutKind, MasterPosition, OutputId, WindowId, WorkspaceId,
        WorkspaceLocation, WorkspaceSnapshot,
    };

    use super::{
        EventTracker, ObservationFailureTransition, ObservedState, ObservedWindow,
        ObservedWindowMetadata,
    };

    #[test]
    fn observation_coalesces_categories_in_deterministic_order() {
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
    fn status_observation_invalidates_runtime_modes_and_inhibition_without_repeat_events() {
        let mut tracker = EventTracker::default();
        let mut state = observed();
        tracker.seed(state.clone());
        for status in [
            super::ObservedStatus {
                overview: sweets_ipc::OverviewSnapshot {
                    open: false,
                    owns_input: false,
                },
                gaming_mode: true,
                selected_output: None,
                binding_mode: None,
                shortcuts_inhibited: false,
            },
            super::ObservedStatus {
                overview: sweets_ipc::OverviewSnapshot {
                    open: false,
                    owns_input: false,
                },
                gaming_mode: true,
                selected_output: None,
                binding_mode: Some("resize".to_owned()),
                shortcuts_inhibited: false,
            },
            super::ObservedStatus {
                overview: sweets_ipc::OverviewSnapshot {
                    open: false,
                    owns_input: false,
                },
                gaming_mode: true,
                selected_output: None,
                binding_mode: Some("resize".to_owned()),
                shortcuts_inhibited: true,
            },
        ] {
            state.status = status;
            let events = tracker.observe(state.clone());
            assert!(matches!(events.as_slice(), [event] if event.event == EventKind::Status));
            assert!(tracker.observe(state.clone()).is_empty());
        }
        for (open, owns_input) in [(true, true), (false, true), (false, false)] {
            state.status.overview = sweets_ipc::OverviewSnapshot { open, owns_input };
            let events = tracker.observe(state.clone());
            assert!(matches!(events.as_slice(), [event] if event.event == EventKind::Status));
            assert!(tracker.observe(state.clone()).is_empty());
        }
    }

    #[test]
    fn empty_output_selection_invalidates_status_without_changing_window_focus() {
        let mut tracker = EventTracker::default();
        let mut state = observed();
        state.focus = None;
        state.windows.clear();
        state.metadata.clear();
        tracker.seed(state.clone());
        for selected in [Some("left"), Some("right"), None] {
            state.status.selected_output = selected.map(|name| OutputId(name.to_owned()));
            let events = tracker.observe(state.clone());
            assert!(matches!(events.as_slice(), [event] if event.event == EventKind::Status));
            assert!(tracker.observe(state.clone()).is_empty());
        }
    }

    #[test]
    fn keyboard_observation_invalidates_names_group_and_tracking_without_repeat_events() {
        let mut tracker = EventTracker::default();
        let mut state = observed();
        tracker.seed(state.clone());
        for keyboard in [
            sweets_ipc::KeyboardSnapshot {
                layouts: vec!["English (US)".to_owned(), "Latvian".to_owned()],
                active_layout: 0,
                track_layout: sweets_ipc::KeyboardTrackLayout::Global,
            },
            sweets_ipc::KeyboardSnapshot {
                layouts: vec!["English (US)".to_owned(), "Latvian".to_owned()],
                active_layout: 1,
                track_layout: sweets_ipc::KeyboardTrackLayout::Global,
            },
            sweets_ipc::KeyboardSnapshot {
                layouts: vec!["English (US)".to_owned(), "Latvian".to_owned()],
                active_layout: 1,
                track_layout: sweets_ipc::KeyboardTrackLayout::Window,
            },
        ] {
            state.keyboard = keyboard;
            let events = tracker.observe(state.clone());
            assert!(matches!(events.as_slice(), [event] if event.event == EventKind::Keyboard));
            assert!(tracker.observe(state.clone()).is_empty());
        }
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
    fn group_identity_order_and_shown_changes_emit_window_events() {
        let mut tracker = EventTracker::default();
        let mut state = observed();
        tracker.seed(state.clone());
        for group in [
            Some(sweets_ipc::WindowGroupSnapshot {
                locked: false,
                id: 1,
                index: 0,
                shown: true,
            }),
            Some(sweets_ipc::WindowGroupSnapshot {
                locked: false,
                id: 1,
                index: 0,
                shown: false,
            }),
            Some(sweets_ipc::WindowGroupSnapshot {
                locked: false,
                id: 1,
                index: 1,
                shown: false,
            }),
            Some(sweets_ipc::WindowGroupSnapshot {
                locked: true,
                id: 1,
                index: 1,
                shown: false,
            }),
            Some(sweets_ipc::WindowGroupSnapshot {
                locked: false,
                id: 2,
                index: 1,
                shown: false,
            }),
            None,
        ] {
            state.windows[0].group = group;
            let events = tracker.observe(state.clone());
            assert!(
                matches!(events.as_slice(), [event] if matches!(event.event, EventKind::Window(_)))
            );
            assert!(tracker.observe(state.clone()).is_empty());
        }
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
    fn workspace_urgency_emits_only_when_aggregate_changes() {
        let mut tracker = EventTracker::default();
        let baseline = observed();
        tracker.seed(baseline.clone());
        let mut first = baseline;
        first.workspaces[0].urgent = true;
        assert!(matches!(tracker.observe(first.clone()).as_slice(), [event]
            if matches!(event.event, EventKind::Workspace(_))));
        // second window may become urgent without changing the workspace's
        // already-true aggregate. The workspace history stays quiet.
        first.windows[0].urgent = true;
        let events = tracker.observe(first.clone());
        assert!(
            events
                .iter()
                .all(|event| !matches!(event.event, EventKind::Workspace(_)))
        );
        first.workspaces[0].urgent = false;
        assert!(
            tracker
                .observe(first)
                .iter()
                .any(|event| matches!(event.event, EventKind::Workspace(_)))
        );
    }

    #[test]
    fn mapped_membership_change_emits_workspace_event() {
        let mut tracker = EventTracker::default();
        let baseline = observed();
        tracker.seed(baseline.clone());

        let mut changed = baseline;
        changed.workspaces[0].windows.push(WindowId(2));
        let events = tracker.observe(changed);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].event, EventKind::Workspace(_)));
    }

    #[test]
    fn scrolling_position_change_invalidates_the_window_without_a_geometry_change() {
        let mut tracker = EventTracker::default();
        let mut state = observed();
        state.windows[0].scrolling =
            Some(sweets_ipc::WindowScrollingSnapshot { column: 2, row: 1 });
        tracker.seed(state.clone());

        state.windows[0].scrolling =
            Some(sweets_ipc::WindowScrollingSnapshot { column: 1, row: 1 });
        let events = tracker.observe(state.clone());
        assert_eq!(events.len(), 1);
        let EventKind::Window(event) = &events[0].event else {
            panic!("expected a window event");
        };
        assert_eq!(event.windows, vec![WindowId(1)]);
        assert!(tracker.observe(state).is_empty());
    }

    #[test]
    fn scratchpad_startup_and_retirement_invalidate_without_window_changes() {
        let mut tracker = EventTracker::default();
        let mut state = observed();
        state.scratchpads.push(sweets_ipc::ScratchpadSnapshot {
            name: "terminal".to_owned(),
            active: true,
            startup: sweets_ipc::ScratchpadStartup::Idle,
            root: None,
            family: Vec::new(),
            host: None,
            desired_visible: false,
        });
        tracker.seed(state.clone());
        state.scratchpads[0].startup = sweets_ipc::ScratchpadStartup::Launching;
        state.scratchpads[0].desired_visible = true;
        let events = tracker.observe(state.clone());
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].event, EventKind::Scratchpad));
        assert!(tracker.observe(state.clone()).is_empty());
        state.scratchpads[0].active = false;
        state.scratchpads[0].startup = sweets_ipc::ScratchpadStartup::Idle;
        state.scratchpads[0].desired_visible = false;
        let events = tracker.observe(state.clone());
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].event, EventKind::Scratchpad));
        state.scratchpads.clear();
        let events = tracker.observe(state);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].event, EventKind::Scratchpad));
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

        tracker.seed(observed());
        assert!(tracker.settled_observation().is_some());
        tracker.note_observation_failure();
        assert!(
            tracker.settled_observation().is_none(),
            "an unreported recovery must take the full path"
        );
        tracker.seed(observed());
        assert_eq!(tracker.finish_observation_recovery(), None);

        tracker.note_observation_failure();
        tracker.break_observation();
        assert_eq!(tracker.finish_observation_recovery(), None);
    }

    #[test]
    fn metadata_change_emits_one_window_metadata_event_naming_that_window() {
        let mut tracker = EventTracker::default();
        let baseline = observed();
        tracker.seed(baseline.clone());

        let mut changed = baseline;
        changed.metadata[0].title = Some("build running".to_owned());
        let events = tracker.observe(changed.clone());
        assert_eq!(events.len(), 1);
        let EventKind::WindowMetadata(event) = &events[0].event else {
            panic!("expected a window metadata event");
        };
        assert_eq!(event.windows, vec![WindowId(1)]);

        // a re-resolved icon with identical sizes still raises an event,
        // because its pixels are fetchable and may differ
        changed.metadata[0].icon = Some(7);
        let events = tracker.observe(changed);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].event, EventKind::WindowMetadata(_)));
    }

    #[test]
    fn an_arriving_window_is_reported_by_the_window_event_alone() {
        let mut tracker = EventTracker::default();
        let baseline = observed();
        tracker.seed(baseline.clone());

        let mut changed = baseline;
        let mut arrival = changed.windows[0].clone();
        arrival.id = WindowId(2);
        changed.windows.push(arrival);
        let mut metadata = changed.metadata[0].clone();
        metadata.id = WindowId(2);
        metadata.title = Some("second".to_owned());
        changed.metadata.push(metadata);

        let events = tracker.observe(changed);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].event, EventKind::Window(_)));
    }

    #[test]
    fn layer_events_coalesce_changes_and_include_departed_ids() {
        let layer = serde_json::from_value::<sweets_ipc::LayerSnapshot>(serde_json::json!({
            "id": 1, "namespace": "panel", "layer": "top", "mapped": true,
            "requested_output": "HL-1", "explicit_output": false, "output": "HL-1",
            "geometry": {"position": [0, 0], "size": [400, 30]},
            "keyboard_interactivity": "none",
            "appearance": {"opacity": 1.0, "blur_policy": "inherit", "blur_mode": "scene",
                "blur_mode_overridden": false, "blur_ignore_alpha": null,
                "global_blur_enabled": false, "client_blur_requested": false,
                "blur_effect_requested": false}
        }))
        .expect("valid public layer snapshot");
        let mut before = observed();
        before.layers = vec![
            layer.clone(),
            sweets_ipc::LayerSnapshot {
                id: sweets_ipc::LayerId(2),
                ..layer.clone()
            },
        ];
        let mut tracker = EventTracker::default();
        tracker.seed(before.clone());
        assert!(tracker.observe(before.clone()).is_empty());
        let mut after = before;
        after.layers = vec![
            sweets_ipc::LayerSnapshot {
                id: sweets_ipc::LayerId(3),
                ..layer
            },
            after.layers.remove(0),
        ];
        after.layers[1].keyboard_interactivity = sweets_ipc::LayerKeyboardInteractivity::OnDemand;
        let events = tracker.observe(after.clone());
        assert!(
            matches!(events.as_slice(), [event] if event.event == EventKind::Layer(
                sweets_ipc::LayerEvent { layers: vec![sweets_ipc::LayerId(1), sweets_ipc::LayerId(2), sweets_ipc::LayerId(3)] }
            ))
        );
        after.layers.reverse();
        assert!(
            tracker.observe(after).is_empty(),
            "enumeration order is not layer state"
        );
    }

    fn observed() -> ObservedState {
        ObservedState {
            revisions: Default::default(),
            scratchpads: Vec::new(),
            captures: Vec::new(),
            focus: Some(WindowId(1)),
            windows: vec![ObservedWindow {
                toplevel_identifier: None,
                id: WindowId(1),
                parent: None,
                workspace: WorkspaceLocation::Numbered(WorkspaceId(1)),
                output: None,
                focus_recency: None,
                floating: false,
                scrolling: None,
                group: None,
                pinned: false,
                maximized: false,
                minimized: false,
                fullscreen: false,
                windowed_fullscreen: false,
                urgent: false,
                unresponsive: false,
                keep_awake: false,
                target: Some(crate::layout::LayoutRect::new((0, 0), (100, 100))),
            }],
            metadata: vec![ObservedWindowMetadata {
                id: WindowId(1),
                title: Some("shell".to_owned()),
                app_id: Some("foot".to_owned()),
                class: None,
                instance: None,
                icon: Some(3),
            }],
            workspaces: vec![
                WorkspaceSnapshot {
                    id: WorkspaceId(1),
                    output: None,
                    active: true,
                    name: "1".to_owned(),
                    urgent: false,
                    layout: LayoutKind::Tile,
                    master_position: MasterPosition::Left,
                    open_as_floating: false,
                    windows: vec![WindowId(1)],
                },
                WorkspaceSnapshot {
                    id: WorkspaceId(2),
                    output: None,
                    active: false,
                    name: "2".to_owned(),
                    urgent: false,
                    layout: LayoutKind::Tile,
                    master_position: MasterPosition::Left,
                    open_as_floating: false,
                    windows: Vec::new(),
                },
            ],
            layers: Vec::new(),
            outputs: Vec::new(),
            inputs: Vec::new(),
            keyboard: sweets_ipc::KeyboardSnapshot {
                layouts: vec!["English (US)".to_owned()],
                active_layout: 0,
                track_layout: sweets_ipc::KeyboardTrackLayout::Global,
            },
            status: super::ObservedStatus {
                overview: sweets_ipc::OverviewSnapshot {
                    open: false,
                    owns_input: false,
                },
                gaming_mode: false,
                selected_output: None,
                binding_mode: None,
                shortcuts_inhibited: false,
            },
            config: ConfigEvent {
                generation: 0,
                reload_pending: false,
                failed: false,
            },
            locked: false,
            shutdown_requested: false,
        }
    }
}
