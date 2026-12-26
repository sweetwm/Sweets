use std::collections::HashSet;

use super::lifecycle::nearest_output;
use crate::desktop::{DesktopState, OutputId, OutputRecord, WorkspaceId, WorkspacePin};

impl DesktopState {
    pub(in crate::desktop) fn workspace_pin_allows_output(
        &self,
        workspace: WorkspaceId,
        output: OutputId,
    ) -> bool {
        !self.workspace_pins.iter().any(|pin| {
            pin.workspace.number() == workspace.number()
                && self
                    .resolve_workspace_pin(pin, &self.outputs)
                    .is_some_and(|owner| owner != output)
        })
    }

    /// whether a workspace can be shown, rather than hidden behind a pin elsewhere
    pub(in crate::desktop) fn workspace_reachable(&self, workspace: WorkspaceId) -> bool {
        self.workspace_enabled(workspace)
            && workspace
                .output()
                .is_none_or(|output| self.workspace_pin_allows_output(workspace, output))
    }

    pub(in crate::desktop) fn resolve_workspace_pin(
        &self,
        pin: &WorkspacePin,
        outputs: &[OutputRecord],
    ) -> Option<OutputId> {
        let connector = sweets_config::resolve_monitor_preference(
            &pin.monitors,
            outputs
                .iter()
                .map(|output| output.monitor_identity.borrowed()),
        )?;
        outputs
            .iter()
            .find(|output| output.name == connector)
            .map(|output| output.id)
    }

    pub(super) fn fill_unassigned_outputs(&self, outputs: &mut [OutputRecord]) {
        let connected_pins = self.connected_pin_owners(outputs);
        if self.workspace_mode == sweets_config::WorkspaceMode::PerMonitor {
            for output in outputs
                .iter_mut()
                .filter(|output| output.workspace.is_none())
            {
                output.workspace = connected_pins
                    .iter()
                    .filter(|(_, owner)| *owner == output.id)
                    .map(|(workspace, _)| *workspace)
                    .min_by_key(|workspace| workspace.number())
                    .or_else(|| {
                        (1..=self.workspace_count)
                            .find(|number| {
                                connected_pins.iter().all(|(workspace, owner)| {
                                    workspace.number() != *number || *owner == output.id
                                })
                            })
                            .map(|number| WorkspaceId::for_output(number, output.id))
                    });
            }
            return;
        }
        let mut assigned = outputs
            .iter()
            .filter_map(|output| output.workspace)
            .collect::<HashSet<_>>();
        for output in outputs
            .iter_mut()
            .filter(|output| output.workspace.is_none())
        {
            output.workspace = self
                .workspaces
                .iter()
                .filter_map(|workspace| workspace.id.numbered().map(|id| (workspace, id)))
                .filter(|(_, id)| self.workspace_enabled(*id))
                .find(|(workspace, id)| {
                    workspace.home_output == Some(output.id)
                        && !assigned.contains(id)
                        && workspace_allowed_on_output(*id, output.id, &connected_pins)
                })
                .or_else(|| {
                    self.workspaces
                        .iter()
                        .filter_map(|workspace| workspace.id.numbered().map(|id| (workspace, id)))
                        .filter(|(_, id)| self.workspace_enabled(*id))
                        .find(|(workspace, id)| {
                            workspace.home_output.is_none()
                                && !assigned.contains(id)
                                && workspace_allowed_on_output(*id, output.id, &connected_pins)
                        })
                })
                .or_else(|| {
                    self.workspaces
                        .iter()
                        .filter_map(|workspace| workspace.id.numbered().map(|id| (workspace, id)))
                        .filter(|(_, id)| self.workspace_enabled(*id))
                        .find(|(_, id)| {
                            !assigned.contains(id)
                                && workspace_allowed_on_output(*id, output.id, &connected_pins)
                        })
                })
                .map(|(_, id)| id);
            if let Some(workspace) = output.workspace {
                assigned.insert(workspace);
            }
        }
    }

    pub(super) fn reconcile_workspace_pins(
        &mut self,
        outputs: &mut [OutputRecord],
        selected_workspace: Option<WorkspaceId>,
    ) -> Option<WorkspaceId> {
        if self.workspace_mode == sweets_config::WorkspaceMode::PerMonitor {
            return self.reconcile_per_monitor_pins(outputs, selected_workspace);
        }
        let connected = self.connected_pin_owners(outputs);
        for (workspace, output) in &connected {
            if let Some(record) = self.workspace_mut((*workspace).into()) {
                record.home_output = Some(*output);
            }
        }

        for pin in self.workspace_pins.clone() {
            if connected
                .iter()
                .any(|(workspace, _)| *workspace == pin.workspace)
            {
                continue;
            }
            let active_home = self
                .workspace(pin.workspace.into())
                .and_then(|workspace| workspace.home_output)
                .filter(|home| outputs.iter().any(|output| output.id == *home));
            let visible = outputs
                .iter()
                .find(|output| output.workspace == Some(pin.workspace))
                .map(|output| output.id);
            let fallback = active_home.or(visible).or_else(|| {
                let bounds = self
                    .workspace(pin.workspace.into())
                    .and_then(|workspace| workspace.last_bounds);
                nearest_output(outputs, bounds).map(|index| outputs[index].id)
            });
            if let Some(record) = self.workspace_mut(pin.workspace.into()) {
                record.home_output = fallback;
            }
        }

        let mut winners = Vec::new();
        for output in outputs.iter() {
            let mut candidates = connected
                .iter()
                .filter(|(_, owner)| *owner == output.id)
                .map(|(workspace, _)| *workspace)
                .collect::<Vec<_>>();
            candidates.sort_by_key(|workspace| workspace.number());
            let winner = selected_workspace
                .filter(|selected| candidates.contains(selected))
                .or_else(|| {
                    output
                        .workspace
                        .filter(|current| candidates.contains(current))
                })
                .or_else(|| candidates.first().copied());
            if let Some(winner) = winner {
                winners.push((output.id, winner));
            }
        }
        for output in outputs.iter_mut() {
            output.workspace = output
                .workspace
                .filter(|workspace| workspace_allowed_on_output(*workspace, output.id, &connected));
        }
        for (owner, workspace) in winners {
            if let Some(output) = outputs.iter_mut().find(|output| output.id == owner) {
                output.workspace = Some(workspace);
            }
        }
        selected_workspace
    }

    fn connected_pin_owners(&self, outputs: &[OutputRecord]) -> Vec<(WorkspaceId, OutputId)> {
        self.workspace_pins
            .iter()
            .filter(|pin| self.workspace_enabled(pin.workspace))
            .filter_map(|pin| {
                self.resolve_workspace_pin(pin, outputs).map(|owner| {
                    let workspace =
                        if self.workspace_mode == sweets_config::WorkspaceMode::PerMonitor {
                            WorkspaceId::for_output(pin.workspace.number(), owner)
                        } else {
                            pin.workspace
                        };
                    (workspace, owner)
                })
            })
            .collect()
    }

    fn reconcile_per_monitor_pins(
        &mut self,
        outputs: &mut [OutputRecord],
        selected_workspace: Option<WorkspaceId>,
    ) -> Option<WorkspaceId> {
        let connected = self.connected_pin_owners(outputs);
        let focused = selected_workspace
            .and_then(|selected| self.workspace(selected.into()))
            .and_then(|workspace| workspace.focused);
        let selected_workspace = selected_workspace.map(|selected| {
            connected
                .iter()
                .find(|(target, _)| target.number() == selected.number())
                .map_or(selected, |(target, _)| *target)
        });
        for (target, owner) in &connected {
            if let Some(output) = outputs.iter().find(|output| output.id == *owner) {
                self.relocate_workspace(*target, output.work_area, None);
            }
            let sources = self
                .workspaces
                .iter()
                .filter_map(|workspace| workspace.id.numbered())
                .filter(|workspace| workspace.number() == target.number() && workspace != target)
                .collect::<Vec<_>>();
            for source in sources {
                self.evacuate_workspace(source, *target);
            }
        }
        if let (Some(selected), Some(focused)) = (selected_workspace, focused)
            && self
                .view(focused)
                .is_some_and(|view| view.workspace == selected.into())
            && let Some(workspace) = self.workspace_mut(selected.into())
        {
            workspace.focused = Some(focused);
        }
        for output in outputs.iter_mut() {
            if output.workspace.is_some_and(|workspace| {
                connected.iter().any(|(pinned, owner)| {
                    pinned.number() == workspace.number() && *owner != output.id
                })
            }) {
                output.workspace = None;
            }
        }

        for output in outputs.iter_mut() {
            let mut owned = connected
                .iter()
                .filter(|(_, owner)| *owner == output.id)
                .map(|(workspace, _)| *workspace)
                .collect::<Vec<_>>();
            owned.sort_by_key(|workspace| workspace.number());
            let winner = selected_workspace
                .filter(|selected| owned.contains(selected))
                .or_else(|| output.workspace.filter(|current| owned.contains(current)))
                .or_else(|| owned.first().copied());
            if let Some(winner) = winner {
                output.workspace = Some(winner);
            }
        }
        selected_workspace
    }
}

pub(in crate::desktop) fn workspace_pins(
    rules: &[sweets_config::WorkspaceRule],
) -> Vec<WorkspacePin> {
    let mut pins = rules
        .iter()
        .filter_map(|rule| {
            if rule.monitors().is_empty() {
                return None;
            }
            Some(WorkspacePin {
                workspace: WorkspaceId::from_number(rule.number())?,
                monitors: rule.monitors().to_vec(),
            })
        })
        .collect::<Vec<_>>();
    pins.sort_by_key(|pin| pin.workspace.number());
    pins
}

fn workspace_allowed_on_output(
    workspace: WorkspaceId,
    output: OutputId,
    connected_pins: &[(WorkspaceId, OutputId)],
) -> bool {
    connected_pins
        .iter()
        .find(|(candidate, _)| candidate.number() == workspace.number())
        .is_none_or(|(_, owner)| *owner == output)
}
