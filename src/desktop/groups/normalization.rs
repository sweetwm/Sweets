use super::{DesktopState, WorkspaceRef};

impl DesktopState {
    pub(in crate::desktop) fn normalize_groups(&mut self, workspace: WorkspaceRef) {
        let Some(order) = self
            .workspace(workspace)
            .map(|record| record.tiled_order.clone())
        else {
            return;
        };
        let mut closed = Vec::new();
        let mut index = 0;
        while index < order.len() {
            let Some(old) = self.view(order[index]).and_then(|view| view.group) else {
                index += 1;
                continue;
            };
            let mut end = index;
            while end + 1 < order.len()
                && self.view(order[end + 1]).and_then(|view| view.group) == Some(old)
            {
                end += 1;
            }
            let group = if closed.contains(&old) {
                self.next_group()
            } else {
                Some(old)
            };
            if group != Some(old)
                && self.group_locked(old)
                && let Some(group) = group
            {
                self.locked_groups.insert(group);
            }
            closed.push(old);
            if group != Some(old)
                && let Some(group) = group
                && let Some(visible) = self.group_tab_bars.get(&old).copied()
            {
                self.group_tab_bars.insert(group, visible);
            }
            let first = order[index..=end]
                .iter()
                .copied()
                .find(|id| self.participates_in_tiled_layout(*id))
                .or(Some(order[index]));
            let shape = first
                .and_then(|id| self.view(id))
                .map(|view| (view.slot_weights(), view.column_width));
            // a group owns one strip column, even when the layout changes later
            let existing = first
                .and_then(|id| self.view(id))
                .and_then(|view| view.column);
            let shared = existing.is_some_and(|column| {
                order.iter().enumerate().any(|(i, id)| {
                    (i < index || i > end)
                        && self
                            .view(*id)
                            .is_some_and(|view| view.column == Some(column))
                })
            });
            let column = if shared || existing.is_none() {
                self.next_column()
            } else {
                existing.unwrap_or_else(|| self.next_column())
            };
            for id in &order[index..=end] {
                if let Some(view) = self.views.iter_mut().find(|view| view.id == *id) {
                    view.group = group;
                    view.column = Some(column);
                    if let Some((weights, width)) = shape {
                        view.set_slot_weights(weights);
                        view.column_width = width;
                    }
                }
            }
            index = end + 1;
        }
        self.locked_groups
            .retain(|group| self.views.iter().any(|view| view.group == Some(*group)));
        self.group_tab_bars
            .retain(|group, _| self.views.iter().any(|view| view.group == Some(*group)));
    }
}
