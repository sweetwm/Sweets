use tracing::debug;

use crate::{
    desktop::{DesktopState, Direction, SlotMemory, ViewId, WorkspaceRef},
    layout::{LayoutKind, LayoutRect, MasterPosition},
};

impl DesktopState {
    /// Where a tiled view moved to another workspace should be inserted, and
    /// the record of the slot it is leaving.
    ///
    /// A move carries a direction rather than a point, so it cannot ask the
    /// question a pointer drop asks. It answers two of its own instead. A view
    /// returning to the workspace it was last moved out of resumes its old
    /// slot, which is what makes a move out and back a round trip rather than a
    /// promotion to master. Otherwise it enters from the edge it crossed, at
    /// its own position along that edge, which is the same rule directional
    /// focus already uses to choose its landing.
    ///
    /// `None` leaves the caller's existing default in place: the view is not
    /// tiled, the destination has no other tile, or there is nothing to go on.
    pub(in crate::desktop) fn entry_index(
        &mut self,
        view: ViewId,
        destination: WorkspaceRef,
        direction: Option<Direction>,
    ) -> Option<usize> {
        if !self.participates_in_layout(view) || self.is_floating(view) {
            return None;
        }
        if let Some(restored) = self.take_remembered_slot(view, destination) {
            debug!(
                view = view.number(),
                index = restored,
                "entering a workspace at the remembered slot"
            );
            return Some(restored);
        }
        self.remember_slot(view);
        let direction = direction?;
        let record = self.workspace(destination)?;
        let (bounds, layout, master) = (record.last_bounds?, record.layout, record.master_position);
        let point = entry_point(bounds, self.target(view)?, direction);
        let lowest = usize::from(!crosses_master_side(layout, master, direction));
        let index = self.prospective_index_at(destination, view, point, lowest);
        debug!(
            view = view.number(),
            ?direction,
            ?master,
            lowest,
            index,
            "entering a workspace with no remembered slot"
        );
        index
    }

    /// The remembered index for a view returning to `destination`, consuming
    /// the memory. An anchor that has since left the workspace answers `None`,
    /// which leaves the entry rule to place the view.
    fn take_remembered_slot(&mut self, view: ViewId, destination: WorkspaceRef) -> Option<usize> {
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

    /// Records the slot a view is about to leave, as the tile ahead of it.
    fn remember_slot(&mut self, view: ViewId) {
        let Some(workspace) = self.workspace_for_view(view) else {
            return;
        };
        let after = self.workspace(workspace).and_then(|record| {
            let position = record
                .tiled_order
                .iter()
                .position(|candidate| *candidate == view)?;
            position
                .checked_sub(1)
                .and_then(|ahead| record.tiled_order.get(ahead).copied())
        });
        if let Some(record) = self.views.iter_mut().find(|record| record.id == view) {
            record.slot_memory = Some(SlotMemory { workspace, after });
        }
    }
}

/// Whether crossing `direction` enters over the master's own side.
///
/// A master spans the whole of the axis it does not split, so a master at the
/// bottom touches the left and right edges exactly as the stack above it does.
/// Entering across such an edge is not entering on the master's side, and the
/// arrival must not displace the resident master merely because its own centre
/// happened to fall in the master's half; only a crossing of the edge the
/// master itself occupies can promote a window. Grid and monocle ignore master
/// position, so they reserve nothing.
fn crosses_master_side(layout: LayoutKind, master: MasterPosition, direction: Direction) -> bool {
    if matches!(layout, LayoutKind::Grid | LayoutKind::Monocle) {
        return true;
    }
    // Moving right crosses the destination's left edge, and so on round.
    let crossed = match direction {
        Direction::Right => MasterPosition::Left,
        Direction::Left => MasterPosition::Right,
        Direction::Down => MasterPosition::Top,
        Direction::Up => MasterPosition::Bottom,
    };
    master == crossed
}

/// A point just inside the edge the view crosses, at its own position along
/// that edge. Its cross-axis centre is clamped into the destination, so a view
/// arriving from a taller or offset output still enters somewhere real.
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
