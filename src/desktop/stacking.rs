//! one-shot ordering of floating peers within a workspace and stacking class

use super::{DesktopState, ViewId, WorkspaceRef};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FloatingStackDirection {
    Raise,
    Lower,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FloatingStackRefusal {
    Locked,
    NoFocus,
    NotFloating,
    Covering,
    MissingStack,
    TransientOrder,
}

impl FloatingStackRefusal {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Locked => "secure session lock is active",
            Self::NoFocus => "no focused window",
            Self::NotFloating => "focused window is tiled",
            Self::Covering => "focused window covers its workspace",
            Self::MissingStack => "focused window is absent from its floating stack",
            Self::TransientOrder => "transient child must remain above its parent",
        }
    }
}

/// a proposed stack mutation, validated against shell relationships before commit
pub(crate) struct FloatingStackMove {
    workspace: WorkspaceRef,
    view: ViewId,
    crossed: Vec<ViewId>,
    ordered: Vec<ViewId>,
}

impl FloatingStackMove {
    pub(crate) fn view(&self) -> ViewId {
        self.view
    }

    pub(crate) fn crossed(&self) -> &[ViewId] {
        &self.crossed
    }
}

impl DesktopState {
    pub(super) fn mark_floating_raised(&mut self, id: ViewId) {
        if self.next_floating_raise == u64::MAX {
            // preserve order if the session exhausts its stacking sequence
            let mut order = self
                .views
                .iter()
                .map(|view| (view.floating_raise, view.id))
                .collect::<Vec<_>>();
            order.sort_by_key(|(stamp, _)| *stamp);
            for (rank, (_, id)) in order.into_iter().enumerate() {
                if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
                    view.floating_raise = (rank as u64).saturating_add(1);
                }
            }
            self.next_floating_raise = (self.views.len() as u64).saturating_add(1);
        }
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.floating_raise = self.next_floating_raise;
            self.next_floating_raise = self.next_floating_raise.saturating_add(1);
        }
    }

    /// merge the host's floating peers without changing collection membership
    /// or moving tiled/covering windows through a stacking barrier
    pub(super) fn merge_scratchpad_floating_stack(&self, stacked: &mut [ViewId]) {
        for output in &self.outputs {
            let tools = self
                .scratchpad_refs()
                .filter(|workspace| self.output_id_for_workspace(*workspace) == Some(output.id))
                .collect::<Vec<_>>();
            if tools.is_empty() {
                continue;
            }
            let covering = tools
                .iter()
                .any(|workspace| self.fullscreen_for_workspace(*workspace).is_some());
            let indices = stacked
                .iter()
                .enumerate()
                .filter_map(|(index, id)| {
                    let view = self.view(*id)?;
                    (self.output_id_for_workspace(view.workspace) == Some(output.id)
                        && view.mode == super::ViewMode::Floating
                        && (view.workspace.is_scratchpad() || !covering && !self.is_covering(*id)))
                    .then_some(index)
                })
                .collect::<Vec<_>>();
            // indices come from this same slice; its length stays fixed
            let mut peers = indices
                .iter()
                .map(|index| stacked[*index])
                .collect::<Vec<_>>();
            peers.sort_by_key(|id| {
                let view = self.view(*id);
                let class = match self.stacking_class(*id) {
                    super::StackingClass::Above => 0,
                    super::StackingClass::Normal => 1,
                    super::StackingClass::Below => 2,
                };
                let stamp = view.map_or(0, |view| {
                    if view.workspace.is_scratchpad() {
                        self.views
                            .iter()
                            .filter(|member| member.workspace == view.workspace)
                            .map(|member| member.floating_raise)
                            .max()
                            .unwrap_or(0)
                    } else {
                        view.floating_raise
                    }
                });
                (class, std::cmp::Reverse(stamp))
            });
            for (index, peer) in indices.into_iter().zip(peers) {
                stacked[index] = peer;
            }
        }
    }

    pub(crate) fn plan_floating_stack_move(
        &self,
        direction: FloatingStackDirection,
    ) -> Result<Option<FloatingStackMove>, FloatingStackRefusal> {
        let id = self.focused().ok_or(FloatingStackRefusal::NoFocus)?;
        if self.is_covering(id) {
            return Err(FloatingStackRefusal::Covering);
        }
        if !self.is_floating(id) {
            return Err(FloatingStackRefusal::NotFloating);
        }
        let workspace = self
            .workspace_for_view(id)
            .ok_or(FloatingStackRefusal::MissingStack)?;
        let output = self.output_id_for_workspace(workspace);
        let shared = self
            .scratchpad_refs()
            .any(|tool| self.output_id_for_workspace(tool) == output && output.is_some());
        let stack = if shared {
            self.stacking_top_to_bottom()
                .filter(|id| {
                    self.is_floating(*id)
                        && self
                            .workspace_for_view(*id)
                            .and_then(|workspace| self.output_id_for_workspace(workspace))
                            == output
                })
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
        } else {
            self.workspace(workspace)
                .ok_or(FloatingStackRefusal::MissingStack)?
                .floating_stack
                .clone()
        };
        let current = stack
            .iter()
            .position(|candidate| *candidate == id)
            .ok_or(FloatingStackRefusal::MissingStack)?;
        let class = self.stacking_class(id);
        let edge = match direction {
            FloatingStackDirection::Raise => stack
                .iter()
                .rposition(|candidate| self.stacking_class(*candidate) == class),
            FloatingStackDirection::Lower => stack
                .iter()
                .position(|candidate| self.stacking_class(*candidate) == class),
        }
        .ok_or(FloatingStackRefusal::MissingStack)?;
        if edge == current {
            return Ok(None);
        }
        let crossed = stack[current.min(edge)..=current.max(edge)]
            .iter()
            .copied()
            .filter(|candidate| *candidate != id && self.stacking_class(*candidate) == class)
            .collect();
        let mut ordered = stack.clone();
        ordered.remove(current);
        ordered.insert(edge, id);
        Ok(Some(FloatingStackMove {
            workspace,
            view: id,
            crossed,
            ordered,
        }))
    }

    pub(crate) fn apply_floating_stack_move(&mut self, proposal: FloatingStackMove) {
        for id in &proposal.ordered {
            self.mark_floating_raised(*id);
        }
        let mut workspaces = proposal
            .ordered
            .iter()
            .filter_map(|id| self.workspace_for_view(*id))
            .collect::<Vec<_>>();
        workspaces.push(proposal.workspace);
        let mut seen = std::collections::HashSet::new();
        workspaces.retain(|workspace| seen.insert(*workspace));
        for workspace in workspaces {
            let mut order = self
                .workspace(workspace)
                .map(|record| record.floating_stack.clone())
                .unwrap_or_default();
            order.sort_by_key(|id| self.view(*id).map_or(0, |view| view.floating_raise));
            if let Some(record) = self.workspace_mut(workspace) {
                record.floating_stack = order;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desktop::{OutputDescriptor, StackingClass},
        layout::LayoutRect,
    };

    #[test]
    fn one_shot_order_moves_only_floating_peers_of_the_same_class() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "HL-1",
            LayoutRect::new((0, 0), (1000, 700)),
        )]);
        let above = desktop.create_view(true).expect("above view");
        let lower = desktop.create_view(true).expect("lower view");
        let focused = desktop.create_view(true).expect("focused view");
        for id in [above, lower, focused] {
            assert!(desktop.map_view(id));
        }
        assert!(desktop.set_stacking_class(above, StackingClass::Above));
        assert_eq!(desktop.focused(), Some(focused));
        let workspace = desktop.workspace_for_view(focused);
        let geometry = desktop.target(focused);
        let before = desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        assert_eq!(before, [above, focused, lower]);

        let proposal = desktop
            .plan_floating_stack_move(FloatingStackDirection::Lower)
            .expect("focused view can move")
            .expect("normal peer below");
        assert_eq!(proposal.crossed(), &[lower]);
        desktop.apply_floating_stack_move(proposal);
        assert_eq!(
            desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
            [above, lower, focused]
        );
        assert_eq!(desktop.focused(), Some(focused));
        assert_eq!(desktop.workspace_for_view(focused), workspace);
        assert_eq!(desktop.target(focused), geometry);
        assert_eq!(desktop.stacking_class(focused), StackingClass::Normal);
        assert!(
            desktop
                .plan_floating_stack_move(FloatingStackDirection::Lower)
                .expect("edge is a no-op")
                .is_none()
        );

        let proposal = desktop
            .plan_floating_stack_move(FloatingStackDirection::Raise)
            .expect("focused view can move")
            .expect("normal peer above");
        desktop.apply_floating_stack_move(proposal);
        assert_eq!(desktop.stacking_top_to_bottom().collect::<Vec<_>>(), before);
        assert_eq!(desktop.stacking_class(above), StackingClass::Above);

        let tiled = desktop.create_view(false).expect("tiled view");
        assert!(desktop.map_view(tiled));
        assert_eq!(
            desktop
                .plan_floating_stack_move(FloatingStackDirection::Raise)
                .err(),
            Some(FloatingStackRefusal::NotFloating)
        );
    }
}
