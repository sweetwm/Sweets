use tracing::debug;

use crate::{
    desktop::{DesktopState, Direction, SlotMemory, ViewId, WorkspaceRef, workspace::TiledEntry},
    layout::{LayoutKind, LayoutRect, MasterPosition},
};

impl DesktopState {
    /// where a tiled view moved to another workspace should be inserted, and the record of the slot
    /// it is leaving.
    pub(in crate::desktop) fn entry_index(
        &mut self,
        view: ViewId,
        destination: WorkspaceRef,
        direction: Option<Direction>,
    ) -> TiledEntry {
        if !self.participates_in_layout(view) || self.is_floating(view) {
            return TiledEntry::Default;
        }
        if let Some(restored) = self.take_remembered_slot(view, destination) {
            debug!(
                view = view.number(),
                index = restored,
                "entering a workspace at the remembered slot"
            );
            return TiledEntry::Restored(restored);
        }
        self.remember_slot(view);
        let Some(record) = self.workspace(destination) else {
            return TiledEntry::Default;
        };
        // a strip has no edge slots: an arrival joins after the focused
        // column whichever way it came
        if record.layout == LayoutKind::Scrolling {
            debug!(
                view = view.number(),
                ?direction,
                "entering a scrolling workspace after its focused column"
            );
            return TiledEntry::Default;
        }
        let (Some(direction), Some(bounds), Some(current)) =
            (direction, record.last_bounds, self.target(view))
        else {
            return TiledEntry::Default;
        };
        let (layout, master) = (record.layout, record.master_position);
        let point = entry_point(bounds, current, direction);
        // an arrival joins the stack unless it crosses the master area's own edge
        let lowest = if crosses_master_side(layout, master, direction) {
            0
        } else {
            let arriving = self
                .laid_out_tiles(destination)
                .iter()
                .filter(|id| **id != view)
                .count()
                .saturating_add(1);
            self.master_area_len(destination, arriving)
        };
        let index = self.prospective_index_at(destination, view, point, lowest);
        debug!(
            view = view.number(),
            ?direction,
            ?master,
            lowest,
            index,
            "entering a workspace with no remembered slot"
        );
        index.map_or(TiledEntry::Default, TiledEntry::At)
    }

    /// the remembered index for a view returning to `destination`, consuming
    /// the memory. An anchor that has since left the workspace answers `None`,
    /// which leaves the entry rule to place the view
    pub(in crate::desktop) fn take_remembered_slot(
        &mut self,
        view: ViewId,
        destination: WorkspaceRef,
    ) -> Option<usize> {
        let memory = self
            .view(view)
            .and_then(|view| view.slot_memory)
            .filter(|memory| memory.workspace == destination)?;
        let index = match memory.after {
            None => Some(0),
            Some(anchor) => self
                .workspace(destination)
                .and_then(|workspace| {
                    workspace
                        .tiled_order
                        .iter()
                        .position(|candidate| *candidate == anchor)
                })
                .map(|position| position.saturating_add(1)),
        };
        if index.is_some()
            && let Some(view) = self.views.iter_mut().find(|record| record.id == view)
        {
            view.slot_memory = None;
        }
        index
    }

    /// records the slot a view is about to leave, as the tile ahead of it
    pub(in crate::desktop) fn remember_slot(&mut self, view: ViewId) {
        let Some(workspace) = self.workspace_for_view(view) else {
            return;
        };
        let Some(record) = self.workspace(workspace) else {
            return;
        };
        let Some(position) = record
            .tiled_order
            .iter()
            .position(|candidate| *candidate == view)
        else {
            return;
        };
        let after = position
            .checked_sub(1)
            .and_then(|ahead| record.tiled_order.get(ahead).copied());
        if let Some(record) = self.views.iter_mut().find(|record| record.id == view) {
            record.slot_memory = Some(SlotMemory { workspace, after });
        }
    }
}

/// whether crossing `direction` enters over the master's own side
fn crosses_master_side(layout: LayoutKind, master: MasterPosition, direction: Direction) -> bool {
    if matches!(layout, LayoutKind::Grid | LayoutKind::Monocle) {
        return true;
    }
    // moving right crosses the destination's left edge, and so on round.
    let crossed = match direction {
        Direction::Right => MasterPosition::Left,
        Direction::Left => MasterPosition::Right,
        Direction::Down => MasterPosition::Top,
        Direction::Up => MasterPosition::Bottom,
    };
    master == crossed
}

/// a point just inside the edge the view crosses, at its own position along
/// that edge. Its cross-axis centre is clamped into the destination, so a view
/// arriving from a taller or offset output still enters somewhere real
fn entry_point(bounds: LayoutRect, current: LayoutRect, direction: Direction) -> (f64, f64) {
    let span = |location: i32, size: i32| {
        (
            f64::from(location),
            f64::from(location.saturating_add(size.max(1).saturating_sub(1))),
        )
    };
    let centre = |location: i32, size: i32| f64::from(location) + f64::from(size.max(0)) / 2.0;
    let (left, right) = span(bounds.location.0, bounds.size.0);
    let (top, bottom) = span(bounds.location.1, bounds.size.1);
    match direction {
        Direction::Right => (
            left,
            centre(current.location.1, current.size.1).clamp(top, bottom),
        ),
        Direction::Left => (
            right,
            centre(current.location.1, current.size.1).clamp(top, bottom),
        ),
        Direction::Down => (
            centre(current.location.0, current.size.0).clamp(left, right),
            top,
        ),
        Direction::Up => (
            centre(current.location.0, current.size.0).clamp(left, right),
            bottom,
        ),
    }
}
