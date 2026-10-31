//! layout slots projected from the authoritative window order

use super::{DesktopState, ViewId, ViewRecord, WorkspaceRef};

/// Per-view weights shared by a group; column identity and width have separate policies.
#[derive(Clone, Copy)]
pub(super) struct SlotWeights {
    stack: u32,
    grid: u32,
    column: u32,
}

impl ViewRecord {
    pub(super) fn slot_weights(&self) -> SlotWeights {
        SlotWeights {
            stack: self.stack_weight,
            grid: self.grid_weight,
            column: self.column_weight,
        }
    }

    pub(super) fn set_slot_weights(&mut self, weights: SlotWeights) {
        self.stack_weight = weights.stack;
        self.grid_weight = weights.grid;
        self.column_weight = weights.column;
    }
}

/// A layout representative and the inclusive span it occupies in window order.
#[derive(Clone)]
pub(super) struct TiledSlot {
    pub(super) view: ViewId,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) group: Option<super::GroupId>,
    pub(super) members: Vec<ViewId>,
}

/// One slot allocation, fanned out to each participating member.
#[derive(Clone, Copy)]
pub(super) struct TiledAssignment {
    pub(super) view: ViewId,
    pub(super) target: crate::layout::LayoutRect,
    pub(super) tab_reservation: (u16, u16),
}

/// Layout indices and window-order indices are different when entries are dormant.
#[derive(Default)]
pub(super) struct TiledProjection {
    pub(super) slots: Vec<TiledSlot>,
    order_len: usize,
}

impl TiledProjection {
    pub(super) fn from_slot(slot: TiledSlot) -> Self {
        Self {
            order_len: slot.end + 1,
            slots: vec![slot],
        }
    }

    pub(super) fn views(&self) -> impl ExactSizeIterator<Item = ViewId> + '_ {
        self.slots.iter().map(|slot| slot.view)
    }

    pub(super) fn len(&self) -> usize {
        self.slots.len()
    }

    /// Resolves layout rectangles back to windows at the same projection boundary.
    pub(super) fn assignments(
        &self,
        targets: Vec<crate::layout::LayoutRect>,
        desktop: &DesktopState,
    ) -> Vec<TiledAssignment> {
        self.slots
            .iter()
            .zip(targets)
            .flat_map(|(slot, mut rect)| {
                let mut reservation = (0, 0);
                if slot
                    .group
                    .is_some_and(|group| desktop.group_tab_bar_visible(group, slot.members.len()))
                {
                    let tabs = &desktop.tabs;
                    let available = rect.size.1.saturating_sub(1).max(0);
                    let height = i32::from(tabs.height()).min(available);
                    let gap = i32::from(tabs.gap()).min(available - height);
                    reservation = (height as u16, gap as u16);
                    let reserve = height + gap;
                    rect.location.1 += reserve;
                    rect.size.1 -= reserve;
                }
                slot.members.iter().map(move |view| TiledAssignment {
                    view: *view,
                    target: rect,
                    tab_reservation: reservation,
                })
            })
            .collect()
    }

    /// Converts a layout insertion boundary back into authoritative window order.
    pub(super) fn insertion_index(&self, slot: usize) -> usize {
        self.slots
            .get(slot)
            .map_or(self.order_len, |slot| slot.start)
    }

    pub(super) fn index_before(&self, raw: usize) -> usize {
        self.slots.iter().take_while(|slot| slot.end < raw).count()
    }

    pub(super) fn span_for(&self, view: ViewId) -> Option<(usize, usize)> {
        self.slots
            .iter()
            .find(|slot| slot.members.contains(&view))
            .map(|slot| (slot.start, slot.end))
    }
}

impl DesktopState {
    pub(super) fn tiled_projection(&self, workspace: WorkspaceRef) -> TiledProjection {
        self.workspace(workspace)
            .map(|record| self.project_tiled_order(&record.tiled_order, None, None))
            .unwrap_or_default()
    }

    pub(super) fn project_tiled_order(
        &self,
        order: &[ViewId],
        include: Option<ViewId>,
        exclude: Option<ViewId>,
    ) -> TiledProjection {
        let mut slots = Vec::new();
        let mut start = 0;
        while start < order.len() {
            let group = self.view(order[start]).and_then(|view| view.group);
            let mut end = start;
            if group.is_some() {
                while end + 1 < order.len()
                    && self.view(order[end + 1]).and_then(|view| view.group) == group
                {
                    end += 1;
                }
            }
            let members = order[start..=end]
                .iter()
                .copied()
                .filter(|id| {
                    Some(*id) != exclude
                        && (self.participates_in_tiled_layout(*id)
                            || (include.is_some_and(|included| {
                                included == *id
                                    || self.view(included).and_then(|view| view.group).is_some_and(
                                        |group| {
                                            self.view(*id)
                                                .is_some_and(|view| view.group == Some(group))
                                        },
                                    )
                            }) && self.participates_in_layout(*id)))
                })
                .collect::<Vec<_>>();
            if let Some(view) = self.shown_in(members.iter().copied()) {
                slots.push(TiledSlot {
                    view,
                    start,
                    end,
                    group,
                    members,
                });
            }
            start = end + 1;
        }
        TiledProjection {
            slots,
            order_len: order.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desktop::{OutputDescriptor, TiledMoveAnchor},
        layout::{LayoutKind, LayoutRect},
    };

    #[test]
    fn prospective_placement_converts_slot_boundaries_past_dormant_windows() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (900, 600)),
        )]);
        let views: [ViewId; 3] = std::array::from_fn(|_| {
            desktop
                .create_view(false)
                .expect("an output provides a workspace")
        });
        for view in views {
            assert!(desktop.map_view(view));
        }
        assert!(desktop.set_layout(LayoutKind::Columns));
        let workspace = desktop
            .workspace_for_view(views[0])
            .expect("created view belongs to a workspace");
        let order = desktop
            .workspace(workspace)
            .expect("workspace remains present")
            .tiled_order
            .clone();
        assert!(desktop.set_minimized(order[0], true));
        let entering = desktop
            .create_view(false)
            .expect("an output provides a workspace");
        let projection = desktop.tiled_projection(workspace);
        assert_eq!(projection.views().collect::<Vec<_>>(), order[1..]);
        // each prospective rectangle selects a distinct insertion boundary,
        // including the one past the dormant head
        for (point, raw) in [((150., 300.), 1), ((450., 300.), 2), ((750., 300.), 3)] {
            assert_eq!(
                desktop.prospective_index_at(workspace, entering, point, 0),
                Some(raw)
            );
            let preview = desktop
                .prospective_slot(workspace, entering, raw, None)
                .expect("valid insertion has a preview");
            assert!(preview.location.0 as f64 <= point.0);
            assert!(point.0 < (preview.location.0 + preview.size.0) as f64);
        }
    }

    #[test]
    fn drop_projection_reincludes_only_the_lifted_tile_and_preserves_window_order() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (900, 600)),
        )]);
        let views: [ViewId; 3] = std::array::from_fn(|_| {
            desktop
                .create_view(false)
                .expect("an output provides a workspace")
        });
        for view in views {
            assert!(desktop.map_view(view));
        }
        let workspace = desktop
            .workspace_for_view(views[0])
            .expect("created view belongs to a workspace");
        let order = desktop
            .workspace(workspace)
            .expect("workspace remains present")
            .tiled_order
            .clone();
        assert!(desktop.set_minimized(order[0], true));
        let grab = desktop
            .begin_tiled_move(order[1], TiledMoveAnchor::Preserve)
            .expect("a mapped tile can be lifted");
        assert_eq!(
            desktop
                .tiled_projection(workspace)
                .views()
                .collect::<Vec<_>>(),
            vec![order[2]]
        );
        let preview = desktop.project_tiled_order(&order, Some(grab.view_id()), None);
        assert_eq!(preview.views().collect::<Vec<_>>(), order[1..]);
        assert_eq!(preview.span_for(grab.view_id()), Some((1, 1)));
        assert_eq!(
            desktop
                .workspace(workspace)
                .expect("workspace remains present")
                .tiled_order,
            order
        );
    }
}
