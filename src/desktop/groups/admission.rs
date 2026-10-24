use super::{DesktopState, GroupId};

impl DesktopState {
    pub(in crate::desktop) fn group_locked(&self, group: GroupId) -> bool {
        self.locked_groups.contains(&group)
    }

    pub(in crate::desktop) fn group_accepts_member(&self, group: GroupId) -> bool {
        if self.group_locked(group) {
            tracing::debug!(
                ?group,
                reason = "destination locked",
                "group admission refused"
            );
            return false;
        }
        true
    }

    pub(crate) fn group_lock_toggle(&mut self) -> bool {
        let Some(id) = self.group_action_view("group_lock_toggle") else {
            return false;
        };
        let Some(group) = self.view(id).and_then(|view| view.group) else {
            tracing::debug!(reason = "no group", "group action refused");
            return false;
        };
        if !self.locked_groups.remove(&group) {
            self.locked_groups.insert(group);
        }
        tracing::debug!(
            ?group,
            locked = self.group_locked(group),
            "group admission lock changed"
        );
        true
    }
}
