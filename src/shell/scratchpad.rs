use std::time::{Duration, Instant};
use sweets_config::{ScratchpadAction, ScratchpadConfig, ScratchpadName};

use super::{ShellState, WorkspaceActionOutcome};
use crate::desktop::ScratchpadLaunch;

impl ShellState {
    pub(crate) fn validate_scratchpads(&self, definitions: &[ScratchpadConfig]) -> bool {
        self.desktop.validate_scratchpads(definitions)
    }

    pub(crate) fn replace_scratchpads(&mut self, definitions: &[ScratchpadConfig]) {
        let visible = self.desktop.scratchpad_reload_hides_views(definitions);
        if visible {
            self.capture_resize_presentation();
        }
        self.desktop.replace_scratchpads(definitions);
        if visible {
            self.stage_resize_transaction();
        }
        self.sync_toplevel_configures();
    }

    pub(crate) fn request_scratchpad(
        &mut self,
        name: &ScratchpadName,
        action: ScratchpadAction,
        now: Instant,
        lifetime: Duration,
    ) -> (WorkspaceActionOutcome, Option<ScratchpadLaunch>) {
        // admission is pure with respect to live presentation. A refused/no-op
        // request cannot settle motion, capture pixels or reserve a launch
        let changed = self
            .desktop
            .clone()
            .request_scratchpad(name, action, now, lifetime)
            .0;
        if !changed {
            return (
                WorkspaceActionOutcome {
                    focus: None,
                    switched: false,
                },
                None,
            );
        }
        let visible = self.desktop.scratchpad_has_mapped_root(name);
        if visible {
            self.capture_resize_presentation();
        }
        let special_visible = self.desktop.special_workspace_visible();
        let (switched, launch) = self.desktop.request_scratchpad(name, action, now, lifetime);
        if visible {
            self.finish_special_workspace_change(special_visible);
            self.stage_resize_transaction();
            self.reconfigure_popups_if_transaction_idle();
        }
        self.sync_toplevel_configures();
        tracing::info!(%name, action = action.name(), launching = launch.is_some(), "applied scratchpad request");
        (
            WorkspaceActionOutcome {
                focus: if visible {
                    self.deliver_keyboard_focus()
                } else {
                    None
                },
                switched: switched && visible,
            },
            launch,
        )
    }

    pub(crate) fn fail_scratchpad_launch(&mut self, name: &ScratchpadName, generation: u64) {
        self.desktop.fail_scratchpad_launch(name, generation);
    }

    pub(crate) fn next_scratchpad_deadline(&self) -> Option<Instant> {
        self.desktop.next_scratchpad_deadline()
    }

    pub(crate) fn expire_scratchpad_launches(&mut self, now: Instant) {
        self.desktop.expire_scratchpad_launches(now);
    }

    pub(crate) fn hide_scratchpads_on_outputs(&mut self, names: &[String]) {
        let visible = self.desktop.clone().hide_scratchpads_on_outputs(names);
        if visible {
            self.capture_resize_presentation();
        }
        self.desktop.hide_scratchpads_on_outputs(names);
        if visible {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
        }
    }

    pub(crate) fn hide_all_scratchpads(&mut self) {
        let visible = self.desktop.clone().hide_all_scratchpads();
        if visible {
            self.capture_resize_presentation();
        }
        self.desktop.hide_all_scratchpads();
        if visible {
            self.stage_resize_transaction();
            self.sync_toplevel_configures();
        }
    }
}
