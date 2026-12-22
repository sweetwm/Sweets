use super::{DesktopState, ScratchpadId, visibility::ScratchpadShow};
use crate::desktop::{ViewId, ViewLifecycle, ViewMode, WorkspaceId, WorkspaceRef};
use sweets_config::{OpeningPolicy, ViewIdentity};

impl DesktopState {
    pub(crate) fn claim_scratchpad(
        &mut self,
        id: ViewId,
        identity: &ViewIdentity,
        policy: &OpeningPolicy,
        pointer: Option<(f64, f64)>,
    ) -> bool {
        if identity.is_dialog()
            || identity.is_transient()
            || policy.workspace().is_some()
            || policy.special().is_some()
            || !policy.monitors().is_empty()
            || policy.pinned() == Some(true)
            || policy.floating() == Some(false)
            || matches!(
                policy.group(),
                Some(sweets_config::WindowGroupRule::Join | sweets_config::WindowGroupRule::New)
            )
            || policy.fullscreen() == Some(true)
            || policy.maximized() == Some(true)
        {
            return false;
        }
        let candidates = self
            .scratchpads
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                entry.definition.is_some()
                    && entry.root.is_none()
                    && entry
                        .pending
                        .as_ref()
                        .map_or_else(
                            || entry.definition.as_ref(),
                            |pending| Some(&pending.definition),
                        )
                        .is_some_and(|definition| definition.matcher().matches(identity))
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let Some(&index) = candidates.first() else {
            return false;
        };
        if candidates.len() > 1 {
            tracing::warn!(?id, "multiple scratchpads match; using first declaration");
        }
        let definition = self.scratchpads[index]
            .pending
            .as_ref()
            .map(|pending| &pending.definition)
            .or(self.scratchpads[index].definition.as_ref())
            .cloned();
        let Some(definition) = definition else {
            return false;
        };
        let scratchpad = self.scratchpads[index].id;
        let context = self.scratchpad_context();
        let bounds =
            context.and_then(|context| self.bounds_for_workspace(context.workspace.into()));
        let full_bounds =
            context.and_then(|context| self.full_bounds_for_workspace(context.workspace.into()));
        self.scratchpads[index].workspace.last_bounds = bounds;
        self.scratchpads[index].workspace.last_full_bounds = full_bounds;
        self.scratchpads[index].last_host = context.map(|context| context.workspace);
        self.scratchpads[index].geometry_output = context.map(|context| context.output);
        self.scratchpads[index].root = Some(id);
        self.set_unmapped_workspace(id, WorkspaceRef::Scratchpad(scratchpad));
        self.set_unmapped_floating(id, true);
        self.set_opening_floating_geometry(
            id,
            Some(definition.size()),
            Some(definition.position()),
            pointer,
        );
        self.set_auto_focus_on_map(id, false);
        self.adopt_scratchpad_descendants(id);
        tracing::debug!(?id, name = %definition.name(), "attached scratchpad at opening fence");
        true
    }

    pub(in crate::desktop) fn refresh_scratchpad_geometry(
        &mut self,
        id: ViewId,
        pointer: Option<(f64, f64)>,
    ) -> bool {
        let definition = self
            .scratchpads
            .iter()
            .find(|entry| entry.root == Some(id))
            .and_then(|entry| {
                entry
                    .pending
                    .as_ref()
                    .map(|pending| &pending.definition)
                    .or(entry.definition.as_ref())
            })
            .cloned();
        definition.is_some_and(|definition| {
            !self.set_opening_floating_geometry(
                id,
                Some(definition.size()),
                Some(definition.position()),
                pointer,
            )
        })
    }

    pub(super) fn rehost_scratchpad(&mut self, index: usize, context: super::RevealContext) {
        let bounds = self.bounds_for_workspace(context.workspace.into());
        self.restore_scratchpad_placement(index, context.output, bounds);
        self.scratchpads[index].host = Some(context.host());
        self.scratchpads[index].last_host = Some(context.workspace);
        self.scratchpads[index].workspace.last_bounds = bounds;
        self.scratchpads[index].workspace.last_full_bounds =
            self.full_bounds_for_workspace(context.workspace.into());
    }

    pub(crate) fn prepare_scratchpad_map(&mut self, id: ViewId) {
        let Some(index) = self
            .scratchpads
            .iter()
            .position(|entry| entry.root == Some(id))
        else {
            return;
        };
        let context = self.scratchpad_context();
        let reveal = self.scratchpads[index]
            .reveal
            .take()
            .filter(|reveal| Some(*reveal) == context);
        self.scratchpads[index].pending = None;
        if let Some(reveal) = reveal {
            self.resolve_scratchpad_conflicts(index, reveal.output, ScratchpadShow::Now);
            self.exit_special_over_host(reveal.output);
            self.rehost_scratchpad(index, reveal);
        } else {
            self.scratchpads[index].host = None;
        }
        self.set_auto_focus_on_map(id, reveal.is_some());
    }

    pub(super) fn release_scratchpad_root(&mut self, root: ViewId, target: WorkspaceId) {
        let Some(index) = self
            .scratchpads
            .iter()
            .position(|entry| entry.root == Some(root))
        else {
            return;
        };
        let scratchpad = self.scratchpads[index].id;
        let source = WorkspaceRef::Scratchpad(scratchpad);
        let members = self
            .views
            .iter()
            .filter(|view| view.workspace == source)
            .map(|view| view.id)
            .collect::<Vec<_>>();
        for id in members {
            self.remove_from_workspace(source, id);
            if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
                view.workspace = target.into();
                view.mode = ViewMode::Floating;
                view.presentation = super::super::ViewPresentation::Normal;
                if view.lifecycle == ViewLifecycle::Mapped
                    && let Some(record) = self.workspace_mut(target.into())
                {
                    record.floating_stack.push(id);
                }
            }
        }
        self.scratchpads[index].root = None;
        self.scratchpads[index].host = None;
        self.scratchpads[index].pending = None;
        self.scratchpads[index].reveal = None;
        self.scratchpads[index].focus_loss_armed = false;
        self.scratchpads[index].geometry_output = None;
        self.scratchpads[index].placements.clear();
        if self.focused_scratchpad == Some(scratchpad) {
            self.focused_scratchpad = None;
        }
        self.retile_workspace(source);
        self.retile_workspace(target.into());
    }

    pub(in crate::desktop) fn detach_scratchpad_for_move(&mut self, id: ViewId) {
        let Some(WorkspaceRef::Scratchpad(scratchpad)) = self.workspace_for_view(id) else {
            return;
        };
        let Some(index) = self
            .scratchpads
            .iter()
            .position(|entry| entry.id == scratchpad)
        else {
            return;
        };
        self.scratchpads[index].root = None;
        self.scratchpads[index].host = None;
        self.scratchpads[index].focus_loss_armed = false;
        self.scratchpads[index].geometry_output = None;
        self.scratchpads[index].placements.clear();
        self.scratchpads[index].pending = None;
        self.scratchpads[index].reveal = None;
        if self.focused_scratchpad == Some(self.scratchpads[index].id) {
            self.focused_scratchpad = None;
        }
    }

    pub(in crate::desktop) fn forget_scratchpad_view(&mut self, id: ViewId) {
        let Some(index) = self
            .scratchpads
            .iter()
            .position(|entry| entry.root == Some(id))
        else {
            return;
        };
        let source = WorkspaceRef::Scratchpad(self.scratchpads[index].id);
        let hidden = self.output_id_for_workspace(source).is_none();
        let survivors = self
            .views
            .iter()
            .filter(|view| view.workspace == source && view.id != id)
            .map(|view| view.id)
            .collect::<Vec<_>>();
        let target = self.scratchpad_release_workspace(self.scratchpads[index].last_host);
        self.release_scratchpad_root(id, target);
        if hidden {
            for survivor in survivors {
                self.set_minimized(survivor, true);
            }
        }
        self.prune_scratchpads();
    }

    pub(super) fn scratchpad_release_workspace(
        &self,
        last_host: Option<WorkspaceId>,
    ) -> WorkspaceId {
        if let Some(host) = last_host {
            if self.workspace_enabled(host) && self.workspace(host.into()).is_some() {
                return host;
            }
            tracing::debug!(?host, "scratchpad release skipped unavailable last host");
        }
        self.selected_numbered_workspace_id()
            .or_else(|| {
                self.workspaces
                    .iter()
                    .filter_map(|record| record.id.numbered())
                    .find(|&workspace| self.workspace_enabled(workspace))
            })
            .unwrap_or(super::super::DEFAULT_WORKSPACE)
    }

    pub(in crate::desktop) fn scratchpad_record(
        &self,
        id: ScratchpadId,
    ) -> Option<&super::super::WorkspaceRecord> {
        self.scratchpads
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| &entry.workspace)
    }

    pub(in crate::desktop) fn scratchpad_record_mut(
        &mut self,
        id: ScratchpadId,
    ) -> Option<&mut super::super::WorkspaceRecord> {
        self.scratchpads
            .iter_mut()
            .find(|entry| entry.id == id)
            .map(|entry| &mut entry.workspace)
    }
}
