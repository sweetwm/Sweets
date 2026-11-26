use sweets_config::NewTabPosition;

use super::{DesktopState, GroupId, TabReservation, ViewId};
use crate::{
    desktop::{ViewLifecycle, ViewMode, ViewPresentation},
    layout::LayoutRect,
};

/// A retained opening placement, not membership. Admission consumes it at map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OpeningGroup {
    Join {
        anchor: ViewId,
        group: GroupId,
        position: NewTabPosition,
    },
    New,
}

impl OpeningGroup {
    pub(crate) const fn anchor(self) -> Option<ViewId> {
        match self {
            Self::Join { anchor, .. } => Some(anchor),
            Self::New => None,
        }
    }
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
        let placement = OpeningGroup::Join {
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
        let OpeningGroup::Join {
            anchor: anchor_id,
            group,
            position,
        } = placement
        else {
            return None;
        };
        let view = self.view(id)?;
        let anchor = self.view(anchor_id)?;
        if view.lifecycle != ViewLifecycle::Unmapped
            || view.mode != ViewMode::Tiled
            || view.presentation != ViewPresentation::Normal
            || view.workspace != anchor.workspace
            || anchor.group != Some(group)
            || !self.group_accepts_member(group)
            || !self.is_normal_tiled_participant(anchor_id)
            || self.is_covering(anchor_id)
        {
            return None;
        }
        let after = match position {
            NewTabPosition::Next => anchor_id,
            NewTabPosition::End => *self.group_order(anchor_id)?.last()?,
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
        let anchor = placement.anchor()?;
        let projection = self.tiled_projection(view.workspace);
        let mut slot = projection
            .slots
            .into_iter()
            .find(|slot| slot.members.contains(&anchor))?;
        let shown = self.view(slot.view)?;
        let rect = shown.tab_reservation.slot_around(shown.target?);
        slot.members.push(id);
        let projection = crate::desktop::slots::TiledProjection::from_slot(slot);
        projection
            .assignments(vec![rect], self)
            .into_iter()
            .find(|assignment| assignment.view == id)
            .map(|assignment| assignment.target)
    }

    pub(crate) fn can_open_new_group(&self, id: ViewId) -> bool {
        self.next_group_id < u64::MAX
            && self.view(id).is_some_and(|view| {
                view.lifecycle == ViewLifecycle::Unmapped
                    && view.mode == ViewMode::Tiled
                    && view.presentation == ViewPresentation::Normal
            })
    }

    pub(in crate::desktop) fn reserve_new_opening_group(
        &self,
        id: ViewId,
        slot: LayoutRect,
    ) -> LayoutRect {
        if self
            .view(id)
            .is_some_and(|view| view.opening_group == Some(OpeningGroup::New))
            && self.can_open_new_group(id)
            && self.default_group_tab_bar_visible(1)
        {
            TabReservation::fit(&self.tabs, slot).window_in(slot)
        } else {
            slot
        }
    }

    /// consume the placement at map. Only a new-group decision allocates an identity
    pub(in crate::desktop) fn admit_opening_group(&mut self, id: ViewId) -> Option<usize> {
        let placement = self.view(id)?.opening_group?;
        let OpeningGroup::Join { anchor, group, .. } = placement else {
            let group = self
                .can_open_new_group(id)
                .then(|| self.next_group())
                .flatten();
            if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
                view.opening_group = None;
                if let Some(group) = group {
                    view.group = Some(group);
                    view.column = None;
                } else {
                    tracing::debug!(
                        ?id,
                        reason = "no fresh group or non-tiled opening",
                        "opening group refused"
                    );
                }
            }
            return None;
        };
        let index = self.opening_group_index(id, placement);
        let shape = index
            .and_then(|_| self.view(anchor))
            .map(|anchor| (anchor.slot_weights(), anchor.column, anchor.column_width));
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.opening_group = None;
            if let Some((weights, column, width)) = shape {
                view.group = Some(group);
                view.set_slot_weights(weights);
                view.column = column;
                view.column_width = width;
            }
        }
        if index.is_none() {
            tracing::debug!(
                ?id,
                ?anchor,
                reason = "stale destination or non-tiled opening",
                "opening group refused"
            );
        }
        index
    }
}
