//! shell relationship guard for one-shot floating-stack changes

use tracing::{debug, info};

use crate::desktop::{FloatingStackDirection, FloatingStackRefusal, ViewId};

use super::{ShellState, view::View};

impl ShellState {
    pub(crate) fn reorder_focused_floating(
        &mut self,
        direction: FloatingStackDirection,
    ) -> Result<bool, FloatingStackRefusal> {
        let proposal = match self.desktop.plan_floating_stack_move(direction) {
            Ok(Some(proposal)) => proposal,
            Ok(None) => {
                debug!(
                    ?direction,
                    "floating stack order is already at its class edge"
                );
                return Ok(false);
            }
            Err(reason) => {
                debug!(
                    ?direction,
                    reason = reason.as_str(),
                    "floating stack move refused"
                );
                return Err(reason);
            }
        };
        let id = proposal.view();
        let violates_relation = proposal
            .crossed()
            .iter()
            .copied()
            .any(|peer| match direction {
                FloatingStackDirection::Raise => self.is_transient_child_of(peer, id),
                FloatingStackDirection::Lower => self.is_transient_child_of(id, peer),
            });
        if violates_relation {
            let reason = FloatingStackRefusal::TransientOrder;
            debug!(
                ?id,
                ?direction,
                reason = reason.as_str(),
                "floating stack move refused"
            );
            return Err(reason);
        }
        // presentation may be held by a prior transaction. Capture its
        // current scene before changing policy order, then hand off at the
        // existing transaction boundary without configuring client geometry
        self.capture_resize_presentation();
        self.desktop.apply_floating_stack_move(proposal);
        self.stage_resize_transaction();
        info!(
            ?id,
            ?direction,
            "reordered floating window within its stacking class"
        );
        Ok(true)
    }

    fn is_transient_child_of(&self, child: ViewId, parent: ViewId) -> bool {
        let Some(child) = self.views.iter().find(|view| view.id() == child) else {
            return false;
        };
        let Some(parent) = self.views.iter().find(|view| view.id() == parent) else {
            return false;
        };
        child.parent_surface().as_ref() == Some(parent.root_surface())
            || x11_parent_matches(child, parent)
    }
}

fn x11_parent_matches(child: &View, parent: &View) -> bool {
    child
        .x11_surface()
        .and_then(|surface| surface.is_transient_for())
        .zip(parent.x11_window_id())
        .is_some_and(|(child_parent, parent_window)| child_parent == parent_window)
}
