use super::{DesktopState, GroupId};
use sweets_config::TabBarAction;

impl DesktopState {
    pub(in crate::desktop) fn default_group_tab_bar_visible(&self, members: usize) -> bool {
        !(self.tabs.hide_when_single() && members == 1)
    }

    pub(in crate::desktop) fn group_tab_bar_visible(&self, group: GroupId, members: usize) -> bool {
        self.group_tab_bars
            .get(&group)
            .copied()
            .unwrap_or_else(|| self.default_group_tab_bar_visible(members))
    }

    pub(crate) fn set_group_tab_bar(&mut self, action: TabBarAction) -> bool {
        let Some(id) = self.group_action_view("tab_bar") else {
            return false;
        };
        let Some(group) = self.view(id).and_then(|view| view.group) else {
            tracing::debug!(?action, reason = "no group", "tab bar action refused");
            return false;
        };
        let Some(workspace) = self.workspace_for_view(id) else {
            return false;
        };
        let next = match action {
            TabBarAction::Show => Some(true),
            TabBarAction::Hide => Some(false),
            TabBarAction::Toggle => {
                let projection = self.tiled_projection(workspace);
                let Some(slot) = projection
                    .slots
                    .iter()
                    .find(|slot| slot.group == Some(group))
                else {
                    return false;
                };
                Some(!self.group_tab_bar_visible(group, slot.members.len()))
            }
            TabBarAction::Reset => None,
        };
        if self.group_tab_bars.get(&group).copied() == next {
            tracing::debug!(
                ?action,
                ?group,
                reason = "unchanged",
                "tab bar action refused"
            );
            return false;
        }
        if let Some(visible) = next {
            self.group_tab_bars.insert(group, visible);
        } else {
            self.group_tab_bars.remove(&group);
        }
        self.retile_workspace(workspace);
        tracing::debug!(?action, ?group, visibility = ?next, "group tab bar changed");
        true
    }
}
