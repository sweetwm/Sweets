use sweets_config::NewTabPosition;

use super::{DesktopState, GroupId, ViewId};
use crate::{
    desktop::{ViewLifecycle, ViewMode, ViewPresentation},
    layout::LayoutRect,
};

/// A retained opening placement, not membership. Admission consumes it at map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct OpeningGroup {
    pub(crate) anchor: ViewId,
    group: GroupId,
    position: NewTabPosition,
}

impl DesktopState {
    pub(crate) fn opening_group_enabled(&self) -> bool {
        self.tabs.new_window() == sweets_config::TabNewWindow::Group
    }

    pub(crate) fn opening_group_position(&self) -> NewTabPosition {
        self.tabs.new_tab_position()
    }

    pub(crate) fn resolve_opening_group(
        &self,
        id: ViewId,
        position: NewTabPosition,
    ) -> Option<OpeningGroup> {
        let workspace = self.view(id)?.workspace;
        let anchor = self.workspace(workspace)?.focused?;
        let group = self.view(anchor)?.group?;
        let placement = OpeningGroup {
            anchor,
            group,
            position,
        };
        self.opening_group_index(id, placement)?;
        Some(placement)
    }

    /// Re-stage the retained decision on remap, without consulting live policy.
    pub(crate) fn stage_opening_group(&mut self, id: ViewId, placement: Option<OpeningGroup>) {
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id)
            && view.lifecycle == ViewLifecycle::Unmapped
        {
            view.opening_group = placement;
        }
    }

    fn opening_group_index(&self, id: ViewId, placement: OpeningGroup) -> Option<usize> {
        let view = self.view(id)?;
        let anchor = self.view(placement.anchor)?;
        if view.lifecycle != ViewLifecycle::Unmapped
            || view.mode != ViewMode::Tiled
            || view.presentation != ViewPresentation::Normal
            || view.workspace != anchor.workspace
            || anchor.group != Some(placement.group)
            || !self.group_accepts_member(placement.group)
            || !self.is_normal_tiled_participant(placement.anchor)
            || self.is_covering(placement.anchor)
        {
            return None;
        }
        let after = match placement.position {
            NewTabPosition::Next => placement.anchor,
            NewTabPosition::End => *self.group_order(placement.anchor)?.last()?,
        };
        self.workspace(view.workspace)?
            .tiled_order
            .iter()
            .position(|member| *member == after)
            .map(|index| index + 1)
    }

    /// uses the existing weighted slot and the same reservation as mapped tabs
    pub(in crate::desktop) fn opening_group_target(&self, id: ViewId) -> Option<LayoutRect> {
        let view = self.view(id)?;
        let placement = view.opening_group?;
        self.opening_group_index(id, placement)?;
        let projection = self.tiled_projection(view.workspace);
        let mut slot = projection
            .slots
            .into_iter()
            .find(|slot| slot.members.contains(&placement.anchor))?;
        let shown = self.view(slot.view)?;
        let mut rect = shown.target?;
        let reserve = i32::from(shown.tab_reservation.0) + i32::from(shown.tab_reservation.1);
        rect.location.1 -= reserve;
        rect.size.1 += reserve;
        slot.members.push(id);
        let projection = crate::desktop::slots::TiledProjection::from_slot(slot);
        projection
            .assignments(vec![rect], self)
            .into_iter()
            .find(|assignment| assignment.view == id)
            .map(|assignment| assignment.target)
    }

    /// Validate before changing lifecycle or order. A stale decision never recreates a group.
    pub(in crate::desktop) fn admit_opening_group(&mut self, id: ViewId) -> Option<usize> {
        let placement = self.view(id)?.opening_group?;
        let index = self.opening_group_index(id, placement);
        let shape = index
            .and_then(|_| self.view(placement.anchor))
            .map(|anchor| (anchor.slot_weights(), anchor.column, anchor.column_width));
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.opening_group = None;
            if let Some((weights, column, width)) = shape {
                view.group = Some(placement.group);
                view.set_slot_weights(weights);
                view.column = column;
                view.column_width = width;
            }
        }
        if index.is_none() {
            tracing::debug!(?id, anchor = ?placement.anchor, reason = "stale destination or non-tiled opening", "opening group refused");
        }
        index
    }
}
