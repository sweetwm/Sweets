use super::{
    DesktopState, Instant, Scratchpad, ScratchpadConfig, ScratchpadId, ScratchpadName, WorkspaceRef,
};

impl DesktopState {
    pub(crate) fn validate_scratchpads(&self, definitions: &[ScratchpadConfig]) -> bool {
        let retained = self
            .scratchpads
            .iter()
            .filter(|entry| {
                entry.root.is_some() && !definitions.iter().any(|new| new.name() == &entry.name)
            })
            .count();
        retained + definitions.len() <= sweets_config::MAX_SCRATCHPADS
            && self
                .next_scratchpad_id
                .checked_add(definitions.len() as u64)
                .is_some()
    }

    pub(crate) fn replace_scratchpads(&mut self, definitions: &[ScratchpadConfig]) {
        if !self.validate_scratchpads(definitions) {
            return;
        }
        for entry in &mut self.scratchpads {
            let next = definitions.iter().find(|new| new.name() == &entry.name);
            if next != entry.definition.as_ref() {
                entry.reveal = None;
            }
            if next.is_none() {
                entry.host = None;
                entry.pending = None;
            }
            entry.definition = next.cloned();
        }
        for index in 0..self.scratchpads.len() {
            if self.scratchpads[index].definition.is_none() {
                self.hide_scratchpad_at(index);
            }
        }
        self.prune_scratchpads();
        for definition in definitions {
            if self
                .scratchpads
                .iter()
                .any(|entry| &entry.name == definition.name())
            {
                continue;
            }
            let id = ScratchpadId(self.next_scratchpad_id);
            self.next_scratchpad_id += 1;
            self.scratchpads.push(Scratchpad {
                id,
                name: definition.name().clone(),
                definition: Some(definition.clone()),
                workspace: self.new_configured_workspace(WorkspaceRef::Scratchpad(id), None),
                root: None,
                host: None,
                last_host: None,
                pending: None,
                reveal: None,
                focus_loss_armed: false,
                geometry_output: None,
                placements: Vec::new(),
            });
        }
        self.scratchpads.sort_by_key(|entry| {
            definitions
                .iter()
                .position(|definition| definition.name() == &entry.name)
                .unwrap_or(usize::MAX)
        });
        self.retile_all();
    }

    pub(crate) fn fail_scratchpad_launch(&mut self, name: &ScratchpadName, generation: u64) {
        if let Some(entry) = self
            .scratchpads
            .iter_mut()
            .find(|entry| &entry.name == name)
            && entry
                .pending
                .as_ref()
                .is_some_and(|pending| pending.generation == generation)
        {
            entry.pending = None;
            entry.reveal = None;
        }
    }

    /// false means `expire_scratchpad_launches` would change nothing
    pub(crate) fn scratchpad_launches_need_expiry(&self, now: Instant) -> bool {
        self.scratchpads.iter().any(|entry| {
            entry.reveal.is_some()
                || match &entry.pending {
                    Some(pending) => now >= pending.deadline,
                    None => entry.definition.is_none() && entry.root.is_none(),
                }
        })
    }

    pub(crate) fn expire_scratchpad_launches(&mut self, now: Instant) {
        self.cancel_stale_scratchpad_reveals();
        for entry in &mut self.scratchpads {
            if entry
                .pending
                .as_ref()
                .is_some_and(|pending| now >= pending.deadline)
            {
                tracing::warn!(name = %entry.name, "scratchpad launch expired without an attached window");
                entry.pending = None;
                entry.reveal = None;
            }
        }
        self.prune_scratchpads();
    }

    pub(crate) fn next_scratchpad_deadline(&self) -> Option<Instant> {
        self.scratchpads
            .iter()
            .filter_map(|entry| entry.pending.as_ref().map(|pending| pending.deadline))
            .min()
    }

    pub(super) fn prune_scratchpads(&mut self) {
        self.scratchpads.retain(|entry| {
            entry.definition.is_some() || entry.root.is_some() || entry.pending.is_some()
        });
    }
}
