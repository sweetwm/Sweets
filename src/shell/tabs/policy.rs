//! Group policy enters through the ordinary presentation transaction.

use super::{KeyboardFocusChange, ShellState};
use crate::desktop::{CycleDirection, DesktopState, Direction, TabSelection};

impl ShellState {
    pub(in crate::shell) fn focus_change_is_visual(
        &self,
        change: impl FnOnce(&mut DesktopState) -> bool,
    ) -> bool {
        let mut proposed = self.desktop.clone();
        if !change(&mut proposed) {
            return false;
        }
        let before = self.desktop.stacking_top_to_bottom().collect::<Vec<_>>();
        let after = proposed.stacking_top_to_bottom().collect::<Vec<_>>();
        before.len() != after.len()
            || after.iter().any(|id| !before.contains(id))
            || after
                .iter()
                .any(|id| proposed.target(*id) != self.desktop.target(*id))
    }

    fn change_group(&mut self, change: impl FnOnce(&mut DesktopState) -> bool) -> bool {
        self.capture_resize_presentation();
        if !change(&mut self.desktop) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        true
    }

    pub(crate) fn group_toggle(&mut self) -> bool {
        let owner = self.desktop.focused().filter(|id| {
            self.desktop.layout_for_view(*id) == Some(crate::layout::LayoutKind::Scrolling)
        });
        self.capture_resize_presentation();
        if !self.desktop.group_toggle() {
            self.finish_resize_transactions();
            return false;
        }
        if let Some(view_id) = owner {
            self.pending_layout_reposition =
                super::super::relayout::LayoutRepositionPolicy::TabbedColumn { view_id };
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        true
    }
    pub(crate) fn group_lock_toggle(&mut self) -> bool {
        self.change_group(DesktopState::group_lock_toggle)
    }
    pub(crate) fn set_group_tab_bar(&mut self, action: sweets_config::TabBarAction) -> bool {
        self.change_group(|desktop| desktop.set_group_tab_bar(action))
    }
    pub(crate) fn group_leave(&mut self) -> bool {
        self.change_group(DesktopState::group_leave)
    }
    pub(crate) fn group_join(&mut self, direction: Direction) -> bool {
        self.change_group(|desktop| desktop.group_join(direction))
    }
    pub(crate) fn move_tab(&mut self, direction: CycleDirection) -> bool {
        self.change_group(|desktop| desktop.tab_move(direction))
    }

    pub(crate) fn select_tab(&mut self, selection: TabSelection) -> Option<KeyboardFocusChange> {
        let Some(id) = self.desktop.tab_target(selection) else {
            tracing::debug!(reason = "no matching tab", "tab action refused");
            return None;
        };
        let surface = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .root_surface()
            .clone();
        self.focus_toplevel(&surface)
    }
}
