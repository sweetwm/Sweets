//! dragged window let go over a strip enters it

use tracing::debug;

use super::ColumnId;
use crate::desktop::{DesktopState, ViewId, WorkspaceRef};
use crate::layout::{self, LayoutKind, ShownColumn, StripDrop};

/// drop resolved to a place in a strips tiled order
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::desktop) enum StripEntry {
    /// column of its own at this order index
    Column(usize),
    /// into "column" at this order index
    Join { index: usize, column: ColumnId },
}

impl DesktopState {
    pub(in crate::desktop) fn strip_drop_entry(
        &mut self,
        workspace: WorkspaceRef,
        point: (f64, f64),
    ) -> Option<StripEntry> {
        let record = self.workspace(workspace)?;
        if record.layout != LayoutKind::Scrolling {
            return None;
        }
        let bounds = record.last_bounds?;
        let output = self.full_bounds_for_workspace(workspace);
        let resolved = self.resolve_strip(workspace, bounds)?;
        let axes = resolved.strip.axes();
        let slots = resolved
            .strip
            .slots(self.current_viewport(workspace, &resolved));
        // every span below is in strip order, so the classifier needs no axes
        let mut shown: Vec<ShownColumn> = Vec::with_capacity(resolved.columns.len());
        for ((_, column), slot) in resolved.membership.iter().zip(slots) {
            let primary = axes.along_span(slot);
            let cross = axes.across_screen_span(slot);
            if let Some(entry) = shown.get_mut(*column) {
                entry.members.push(cross);
                continue;
            }
            let drawn = output.map_or(Some(primary), |output| {
                let visible = axes.along_span(output);
                let low = primary.0.max(visible.0);
                let high = primary.1.min(visible.1);
                (high > low).then_some((low, high))
            });
            shown.push(ShownColumn {
                span: primary,
                drawn,
                members: vec![cross],
            });
        }
        let drop = layout::classify_drop(&shown, axes.point(point));
        let runs = self.column_runs(workspace);
        let order = self.workspace(workspace)?.tiled_order.clone();
        let position = |id: ViewId| order.iter().position(|candidate| *candidate == id);
        let entry = match drop {
            StripDrop::Column(index) => {
                StripEntry::Column(runs.get(index).map_or(order.len(), |run| run.start))
            }
            StripDrop::Join { column, member } => {
                let run = runs.get(column)?;
                let index = match run.members.get(member) {
                    Some(id) => position(*id)?,
                    None => position(*run.members.last()?)?.saturating_add(1),
                };
                StripEntry::Join {
                    index,
                    column: run.column,
                }
            }
        };
        debug!(?point, ?drop, ?entry, "window dropped onto a strip");
        Some(entry)
    }

    /// lets `id` go at `point` on its own strip. False when it is not on one
    pub(in crate::desktop) fn drop_onto_own_strip(
        &mut self,
        id: ViewId,
        workspace: WorkspaceRef,
        point: (f64, f64),
    ) -> bool {
        if self
            .workspace(workspace)
            .is_none_or(|record| record.layout != LayoutKind::Scrolling)
        {
            return false;
        }
        let Some(record) = self.workspace_mut(workspace) else {
            return false;
        };
        let Some(from) = record.tiled_order.iter().position(|view| *view == id) else {
            return false;
        };
        record.tiled_order.remove(from);
        let entry = self.strip_drop_entry(workspace, point);
        let index = match entry {
            Some(StripEntry::Column(index)) => {
                self.leave_column(id);
                index
            }
            Some(StripEntry::Join { index, column }) => {
                self.join_column(id, column);
                index
            }
            // nothing else on the strip, so it goes back where it was
            None => from,
        };
        if let Some(record) = self.workspace_mut(workspace) {
            let index = index.min(record.tiled_order.len());
            record.tiled_order.insert(index, id);
        }
        true
    }

    /// makes "id" a member of "column", taking the width its members share
    pub(in crate::desktop) fn join_column(&mut self, id: ViewId, column: ColumnId) {
        let width = self
            .views
            .iter()
            .find(|view| view.id != id && view.column == Some(column))
            .map(|view| view.column_width);
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.column = Some(column);
            if let Some(width) = width {
                view.column_width = width;
            }
        }
    }

    /// "id" starts a column of its own at its next retile
    pub(in crate::desktop) fn leave_column(&mut self, id: ViewId) {
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.column = None;
        }
    }
}
