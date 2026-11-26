use std::time::{Duration, Instant};
use sweets_config::{ScratchpadAction, ScratchpadName};

use super::{
    DesktopState, PendingLaunch, RevealContext, ScratchpadLaunch, ScratchpadRequestOutcome, ViewId,
    visibility::ScratchpadShow,
};
use crate::desktop::WorkspaceRef;

impl DesktopState {
    pub(crate) fn request_scratchpad(
        &mut self,
        name: &ScratchpadName,
        action: ScratchpadAction,
        now: Instant,
        lifetime: Duration,
    ) -> ScratchpadRequestOutcome {
        let Some(index) = self
            .scratchpads
            .iter()
            .position(|entry| &entry.name == name)
        else {
            tracing::debug!(%name, "scratchpad request refused: unknown name");
            return ScratchpadRequestOutcome::default();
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
            let visible = self.scratchpads[index].host.is_some();
            let changed = self.hide_scratchpad_at(index);
            self.retile_workspace(workspace);
            return ScratchpadRequestOutcome {
                changed,
                visible,
                launch: None,
            };
        }
        let Some(context) = context else {
            return ScratchpadRequestOutcome::default();
        };
        if let Some(root) = root {
            if action == ScratchpadAction::Release {
                let visible = self.is_mapped(root);
                self.rehost_scratchpad(index, context);
                let focus = self.scratchpad_focus_target(index).unwrap_or(root);
                self.release_scratchpad_root(root, context.workspace);
                self.focus(focus);
                self.prune_scratchpads();
                return ScratchpadRequestOutcome {
                    changed: true,
                    visible,
                    launch: None,
                };
            }
            if !self.is_mapped(root) {
                return self.set_scratchpad_reveal(index, Some(context));
            }
            return self.show_mapped_scratchpad(index, root, context);
        }
        if self.scratchpads[index].pending.is_some() {
            let reveal =
                if action == ScratchpadAction::Toggle && self.scratchpads[index].reveal.is_some() {
                    None
                } else {
                    Some(context)
                };
            return self.set_scratchpad_reveal(index, reveal);
        }
        let Some(definition) = self.scratchpads[index].definition.clone() else {
            return ScratchpadRequestOutcome::default();
        };
        let Some(generation) = self.next_scratchpad_launch.checked_add(1) else {
            return ScratchpadRequestOutcome::default();
        };
        self.next_scratchpad_launch = generation;
        let mut outcome = self.set_scratchpad_reveal(index, Some(context));
        outcome.launch = Some(ScratchpadLaunch {
            name: name.clone(),
            generation,
            command: definition.command().clone(),
        });
        self.scratchpads[index].pending = Some(PendingLaunch {
            generation,
            deadline: now + lifetime,
            definition,
        });
        outcome.changed = true;
        outcome
    }

    fn show_mapped_scratchpad(
        &mut self,
        index: usize,
        root: ViewId,
        context: RevealContext,
    ) -> ScratchpadRequestOutcome {
        let target = self.scratchpad_focus_target(index).unwrap_or(root);
        let rehosting = self.scratchpads[index].host != Some(context.host());
        let refocusing = self.focused() != Some(target);
        let mut outcome =
            self.resolve_scratchpad_conflicts(index, context.output, ScratchpadShow::Now);
        if !outcome.visible && !rehosting && !refocusing {
            return outcome;
        }
        self.exit_special_over_host(context.output);
        if rehosting {
            self.normalize_scratchpad_covers(index);
        }
        self.rehost_scratchpad(index, context);
        self.retile_workspace(self.scratchpads[index].workspace.id);
        self.focus(target);
        outcome.changed = true;
        outcome.visible = true;
        outcome
    }

    pub(super) fn exit_special_over_host(&mut self, output: super::OutputId) {
        if self.special_output() == Some(output) {
            self.hide_special_workspace();
        }
    }
}
