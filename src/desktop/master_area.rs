//! how many of a workspaces tiled windows form its master area

use sweets_config::MasterCountChange;
use tracing::debug;

use super::{DesktopState, ViewId, WorkspaceRef};
use crate::layout::{LayoutKind, MasterCount};

/// whether a layout splits its master area by the workspace master count
pub(super) fn reads_master_count(layout: LayoutKind) -> bool {
    matches!(
        layout,
        LayoutKind::Tile | LayoutKind::Centered | LayoutKind::Deck
    )
}

impl DesktopState {
    /// the tiled views a workspace lays out, in slot order
    pub(super) fn laid_out_tiles(&self, workspace: WorkspaceRef) -> Vec<ViewId> {
        self.workspace(workspace)
            .map(|record| {
                record
                    .tiled_order
                    .iter()
                    .copied()
                    .filter(|id| self.participates_in_tiled_layout(*id))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// how many of tiles laid-out views sit in the master area; a layout
    /// with no master count treats its first slot as the master
    pub(super) fn master_area_len(&self, workspace: WorkspaceRef, tiles: usize) -> usize {
        match self.workspace(workspace) {
            Some(record) if reads_master_count(record.layout) => {
                record.master_count.effective(tiles)
            }
            _ => tiles.min(1),
        }
    }

    /// adds or removes one master on the selected workspace
    pub(crate) fn change_master_count(&mut self, change: MasterCountChange) -> bool {
        let Some(workspace_id) = self.selected_workspace_id() else {
            return false;
        };
        let Some(layout) = self.workspace(workspace_id).map(|record| record.layout) else {
            return false;
        };
        if !reads_master_count(layout) {
            debug!(
                ?change,
                ?layout,
                "master count ignored: the layout has no master area"
            );
            return false;
        }
        let tiles = self.laid_out_tiles(workspace_id).len();
        // start from what is drawn, so every accepted press changes the layout
        let current = self.master_area_len(workspace_id, tiles);
        let next = match change {
            MasterCountChange::Add => current.saturating_add(1),
            MasterCountChange::Remove => current.saturating_sub(1),
        };
        let accepted = u8::try_from(next).ok().filter(|next| {
            (sweets_config::MasterCount::MIN..=sweets_config::MasterCount::MAX).contains(next)
                && usize::from(*next) <= tiles
        });
        let Some(next) = accepted else {
            debug!(
                ?change,
                current, tiles, "master count ignored: no master to add or remove"
            );
            return false;
        };
        let Some(record) = self.workspace_mut(workspace_id) else {
            return false;
        };
        record.master_count = MasterCount::new(next);
        record.master_count_overridden = true;
        debug!(?change, masters = next, "master count changed");
        self.retile_workspace(workspace_id);
        true
    }

    /// installs the configured master count on every workspace that has not
    /// changed its own
    pub(crate) fn update_default_master_count(&mut self, count: MasterCount) -> bool {
        self.default_master_count = count;
        let mut retile = Vec::new();
        let records = self.workspaces.iter_mut().chain(
            self.specials
                .iter_mut()
                .map(|special| &mut special.workspace),
        );
        for record in records.filter(|record| !record.master_count_overridden) {
            if record.master_count == count {
                continue;
            }
            record.master_count = count;
            if reads_master_count(record.layout) {
                retile.push(record.id);
            }
        }
        for workspace in &retile {
            self.retile_workspace(*workspace);
        }
        !retile.is_empty()
    }
}
