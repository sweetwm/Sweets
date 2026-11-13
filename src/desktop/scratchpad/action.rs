use std::time::{Duration, Instant};
use sweets_config::{ScratchpadAction, ScratchpadName};

use super::{DesktopState, PendingLaunch, ScratchpadLaunch};
use crate::desktop::WorkspaceRef;

impl DesktopState {
    pub(crate) fn request_scratchpad(
        &mut self,
        name: &ScratchpadName,
        action: ScratchpadAction,
        now: Instant,
        lifetime: Duration,
    ) -> (bool, Option<ScratchpadLaunch>) {
        let Some(index) = self
            .scratchpads
            .iter()
            .position(|entry| &entry.name == name)
        else {
            tracing::debug!(%name, "scratchpad request refused: unknown name");
            return (false, None);
        };
        let context = self.scratchpad_context();
        let id = self.scratchpads[index].id;
        let workspace = WorkspaceRef::Scratchpad(id);
        let root = self.scratchpads[index].root;
        let hide = action == ScratchpadAction::Hide
            || action == ScratchpadAction::Toggle
                && self
                    .focused()
                    .is_some_and(|focused| self.workspace_for_view(focused) == Some(workspace))
                && self.scratchpads[index].host == context.map(|context| context.host());
        if hide || action == ScratchpadAction::Release && root.is_none() {
            let changed = self.hide_scratchpad_at(index);
            self.retile_workspace(workspace);
            return (changed, None);
        }
        let Some(context) = context else {
            return (false, None);
        };
        if let Some(root) = root {
            if action == ScratchpadAction::Release {
                self.rehost_scratchpad(index, context);
                let focus = self.scratchpad_focus_target(index).unwrap_or(root);
                self.release_scratchpad_root(root, context.workspace);
                self.focus(focus);
                self.prune_scratchpads();
                return (true, None);
            }
            if !self.is_mapped(root) {
                let changed = self.scratchpads[index].reveal != Some(context);
                self.scratchpads[index].reveal = Some(context);
                return (changed, None);
            }
            let target = self.scratchpad_focus_target(index).unwrap_or(root);
            let changed = self.scratchpads[index].host != Some(context.host())
                || self.focused() != Some(target);
            if !changed {
                return (false, None);
            }
            self.exit_special_over_host(context.output);
            if self.scratchpads[index].host != Some(context.host()) {
                self.normalize_scratchpad_covers(index);
            }
            self.rehost_scratchpad(index, context);
            self.retile_workspace(workspace);
            self.focus(target);
            return (true, None);
        }
        if self.scratchpads[index].pending.is_some() {
            let reveal =
                if action == ScratchpadAction::Toggle && self.scratchpads[index].reveal.is_some() {
                    None
                } else {
                    Some(context)
                };
            let changed = reveal != self.scratchpads[index].reveal;
            self.scratchpads[index].reveal = reveal;
            return (changed, None);
        }
        let Some(definition) = self.scratchpads[index].definition.clone() else {
            return (false, None);
        };
        let Some(generation) = self.next_scratchpad_launch.checked_add(1) else {
            return (false, None);
        };
        self.next_scratchpad_launch = generation;
        self.scratchpads[index].reveal = Some(context);
        self.scratchpads[index].pending = Some(PendingLaunch {
            generation,
            deadline: now + lifetime,
            definition: definition.clone(),
        });
        (
            true,
            Some(ScratchpadLaunch {
                name: name.clone(),
                generation,
                command: definition.command().clone(),
            }),
        )
    }

    pub(super) fn exit_special_over_host(&mut self, output: super::OutputId) {
        if self.special_output() == Some(output) {
            self.hide_special_workspace();
        }
    }
}
