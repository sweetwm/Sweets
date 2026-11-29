use super::{
    DesktopState, OutputId, RevealContext, ScratchpadConfig, ScratchpadId, ScratchpadName,
    ScratchpadRequestOutcome, ViewId, WorkspaceId, WorkspaceRef,
};

#[derive(Clone, Copy)]
pub(super) enum ScratchpadShow {
    OnMap,
    Now,
}

impl DesktopState {
    pub(super) fn resolve_scratchpad_conflicts(
        &mut self,
        index: usize,
        output: OutputId,
        show: ScratchpadShow,
    ) -> ScratchpadRequestOutcome {
        let exclusive = self.scratchpads[index].exclusive();
        let mut outcome = ScratchpadRequestOutcome::default();
        for peer in 0..self.scratchpads.len() {
            if peer == index || !(exclusive || self.scratchpads[peer].exclusive()) {
                continue;
            }
            let entry = &mut self.scratchpads[peer];
            if entry.reveal.is_some_and(|reveal| reveal.output == output) {
                entry.reveal = None;
                outcome.changed = true;
            }
            if matches!(show, ScratchpadShow::Now)
                && entry.host.is_some_and(|host| host.output == output)
            {
                let workspace = entry.workspace.id;
                self.hide_scratchpad_at(peer);
                self.retile_workspace(workspace);
                outcome.changed = true;
                outcome.visible = true;
            }
        }
        outcome
    }

    pub(super) fn set_scratchpad_reveal(
        &mut self,
        index: usize,
        reveal: Option<RevealContext>,
    ) -> ScratchpadRequestOutcome {
        // Keep the shown tool until its replacement has a buffer to present.
        let mut outcome = reveal.map_or_else(ScratchpadRequestOutcome::default, |reveal| {
            self.resolve_scratchpad_conflicts(index, reveal.output, ScratchpadShow::OnMap)
        });
        outcome.changed |= self.scratchpads[index].reveal != reveal;
        self.scratchpads[index].reveal = reveal;
        outcome
    }

    pub(crate) fn scratchpad_reload_hides_views(&self, definitions: &[ScratchpadConfig]) -> bool {
        self.scratchpads.iter().any(|entry| {
            entry.host.is_some()
                && entry.root.is_some_and(|root| self.is_mapped(root))
                && !definitions
                    .iter()
                    .any(|definition| definition.name() == &entry.name)
        })
    }

    pub(in crate::desktop) fn cancel_stale_scratchpad_reveals(&mut self) {
        let context = self.scratchpad_context();
        for entry in &mut self.scratchpads {
            if entry.reveal.is_some() && entry.reveal != context {
                entry.reveal = None;
            }
        }
    }

    pub(in crate::desktop) fn cancel_scratchpad_reveals_except(&mut self, focused: ViewId) {
        for entry in &mut self.scratchpads {
            if entry
                .reveal
                .is_some_and(|context| context.focused != Some(focused))
            {
                entry.reveal = None;
            }
        }
    }

    pub(crate) fn scratchpad_name_for_view(&self, id: ViewId) -> Option<ScratchpadName> {
        let WorkspaceRef::Scratchpad(scratchpad) = self.workspace_for_view(id)? else {
            return None;
        };
        self.scratchpads
            .iter()
            .find(|entry| entry.id == scratchpad)
            .map(|entry| entry.name.clone())
    }

    pub(super) fn scratchpad_context(&self) -> Option<RevealContext> {
        (!self.overview_open).then_some(())?;
        Some(RevealContext {
            output: self.selected_output?,
            workspace: self.selected_numbered_workspace_id()?,
            focused: self.focused(),
            special: self
                .visible_special
                .filter(|visible| Some(visible.output) == self.selected_output)
                .map(|visible| visible.id),
        })
    }

    pub(in crate::desktop) fn scratchpad_output(&self, id: ScratchpadId) -> Option<OutputId> {
        if self.overview_open {
            return None;
        }
        let host = self.scratchpads.iter().find(|entry| entry.id == id)?.host?;
        let output = self.output_id_for_workspace(host.workspace.into())?;
        (output == host.output && self.special_output() != Some(output)).then_some(output)
    }

    pub(in crate::desktop) fn scratchpad_refs(&self) -> impl Iterator<Item = WorkspaceRef> + '_ {
        self.scratchpads
            .iter()
            .map(|entry| WorkspaceRef::Scratchpad(entry.id))
    }

    pub(crate) fn is_scratchpad(&self, id: ViewId) -> bool {
        self.workspace_for_view(id)
            .is_some_and(WorkspaceRef::is_scratchpad)
    }

    pub(crate) fn hidden_scratchpad_contains(&self, id: ViewId) -> bool {
        self.workspace_for_view(id).is_some_and(|workspace| {
            workspace.is_scratchpad() && self.output_id_for_workspace(workspace).is_none()
        })
    }

    pub(in crate::desktop) fn hide_stale_scratchpads(&mut self) {
        self.cancel_stale_scratchpad_reveals();
        let stale = self
            .scratchpads
            .iter()
            .filter(|entry| entry.host.is_some() && self.scratchpad_output(entry.id).is_none())
            .map(|entry| entry.id)
            .collect::<Vec<_>>();
        for index in 0..self.scratchpads.len() {
            if stale.contains(&self.scratchpads[index].id) {
                self.hide_scratchpad_at(index);
            }
        }
    }

    pub(in crate::desktop) fn carry_sticky_scratchpads(
        &mut self,
        output: OutputId,
        from: WorkspaceId,
        to: WorkspaceId,
    ) {
        for entry in &mut self.scratchpads {
            if let Some(host) = &mut entry.host
                && host.output == output
                && host.workspace == from
                && entry
                    .definition
                    .as_ref()
                    .is_some_and(ScratchpadConfig::sticky)
            {
                host.workspace = to;
                entry.last_host = Some(to);
                tracing::debug!(name = %entry.name, workspace = to.number(), "carried sticky scratchpad");
            }
        }
    }

    pub(crate) fn hide_scratchpads_on_outputs(&mut self, names: &[String]) -> bool {
        let outputs = self
            .outputs
            .iter()
            .filter(|output| names.contains(&output.name))
            .map(|output| output.id)
            .collect::<Vec<_>>();
        let mut changed = false;
        for index in 0..self.scratchpads.len() {
            if self.scratchpads[index]
                .host
                .is_some_and(|host| outputs.contains(&host.output))
            {
                changed |= self.hide_scratchpad_at(index);
            } else if self.scratchpads[index]
                .reveal
                .is_some_and(|context| outputs.contains(&context.output))
            {
                self.scratchpads[index].reveal = None;
            }
        }
        self.retile_all();
        changed
    }

    pub(crate) fn hide_all_scratchpads(&mut self) -> bool {
        let mut changed = false;
        for index in 0..self.scratchpads.len() {
            changed |= self.hide_scratchpad_at(index);
        }
        self.focused_scratchpad = None;
        self.retile_all();
        changed
    }
}
