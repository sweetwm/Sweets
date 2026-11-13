use std::time::{Duration, Instant};
use sweets_config::{ScratchpadAction, ScratchpadConfig, ScratchpadName};

use super::{ShellState, WorkspaceActionOutcome};
use crate::desktop::ScratchpadRequestOutcome;

impl ShellState {
    pub(crate) fn scratchpad_snapshot(
        &self,
        name: &ScratchpadName,
    ) -> Option<crate::desktop::ScratchpadSnapshot> {
        self.desktop.scratchpad_snapshot(name)
    }

    pub(crate) fn scratchpad_snapshots(&self) -> Vec<crate::desktop::ScratchpadSnapshot> {
        self.desktop.scratchpad_snapshots()
    }
    pub(crate) fn hidden_scratchpad_name(
        &self,
        id: crate::desktop::ViewId,
    ) -> Option<ScratchpadName> {
        self.desktop
            .hidden_scratchpad_contains(id)
            .then(|| self.desktop.scratchpad_name_for_view(id))
            .flatten()
    }

    pub(crate) fn scratchpad_keyboard_focus_changed(
        &mut self,
        next: crate::desktop::ViewId,
    ) -> bool {
        let hide = self.desktop.scratchpads_losing_keyboard_focus(next);
        let mut changed = false;
        for name in hide {
            changed |= self
                .request_scratchpad(
                    &name,
                    ScratchpadAction::Hide,
                    Instant::now(),
                    Duration::ZERO,
                )
                .0
                .switched;
        }
        changed
    }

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
    ) -> (WorkspaceActionOutcome, ScratchpadRequestOutcome) {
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
                ScratchpadRequestOutcome {
                    changed: false,
                    launch: None,
                },
            );
        }
        let visible = self.desktop.scratchpad_has_mapped_root(name);
        if visible {
            self.capture_resize_presentation();
        }
        let special_visible = self.desktop.special_workspace_visible();
        let (switched, launch) = self.desktop.request_scratchpad(name, action, now, lifetime);
        if visible
            && switched
            && let Some(focused) = self.desktop.focused()
        {
            let target = self.explicit_modal_focus_target(focused);
            self.desktop.focus(target);
        }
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
            ScratchpadRequestOutcome {
                changed: switched,
                launch,
            },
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
