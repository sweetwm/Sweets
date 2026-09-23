//! rolling a workspaces tiled order and reaching its master slot

use tracing::debug;

use super::{CycleDirection, DesktopState, ViewId, WorkspaceRef};
use crate::layout::LayoutKind;

impl DesktopState {
    /// rolls the focused windows tiled order by one, leaving focus alone
    pub(crate) fn rotate_stack(&mut self, direction: CycleDirection) -> bool {
        let Some(current) = self.focused() else {
            debug!(?direction, "rotate ignored: nothing is focused");
            return false;
        };
        if self.is_covering(current) || !self.is_normal_tiled_participant(current) {
            debug!(
                ?direction,
                view = current.number(),
                "rotate ignored: the focused window has no tiled slot"
            );
            return false;
        }
        let Some(workspace_id) = self.workspace_for_view(current) else {
            return false;
        };
        let groups = self.rotation_groups(workspace_id);
        let Some(workspace) = self.workspace_mut(workspace_id) else {
            return false;
        };
        if !rotate_groups(&mut workspace.tiled_order, &groups, direction) {
            debug!(
                ?direction,
                "rotate ignored: the workspace has nothing to roll against"
            );
            return false;
        }
        self.retile_workspace(workspace_id);
        // a strip's columns moved under the camera, so bring the focused one back
        self.reveal_view(current);
        true
    }

    /// exchanges the focused tile or whole strip column with its order neighbour
    pub(crate) fn move_cycled_tile(&mut self, direction: CycleDirection) -> bool {
        let Some(current) = self.focused() else {
            debug!(?direction, "order move ignored: nothing is focused");
            return false;
        };
        if self.is_covering(current) || !self.is_normal_tiled_participant(current) {
            debug!(
                ?direction,
                view = current.number(),
                "order move ignored: focused window has no tiled slot"
            );
            return false;
        }
        let Some(workspace_id) = self.workspace_for_view(current) else {
            return false;
        };
        let groups = self.rotation_groups(workspace_id);
        let Some(current_index) = self
            .workspace(workspace_id)
            .and_then(|workspace| workspace.tiled_order.iter().position(|id| *id == current))
        else {
            return false;
        };
        let Some(position) = groups
            .iter()
            .position(|(start, end)| (*start..=*end).contains(&current_index))
        else {
            return false;
        };
        if groups.len() < 2 {
            debug!(
                ?direction,
                "order move ignored: the workspace has one tile or column"
            );
            return false;
        }
        let other = match direction {
            CycleDirection::Next => (position + 1) % groups.len(),
            CycleDirection::Previous => (position + groups.len() - 1) % groups.len(),
        };
        let Some(workspace) = self.workspace_mut(workspace_id) else {
            return false;
        };
        let pair = if position < other {
            [groups[position], groups[other]]
        } else {
            [groups[other], groups[position]]
        };
        if !rotate_groups(&mut workspace.tiled_order, &pair, direction) {
            return false;
        }
        self.retile_workspace(workspace_id);
        self.reveal_view(current);
        true
    }

    /// focuses the master slot or its stack when the master already has focus
    pub(crate) fn focus_master(&mut self) -> bool {
        let Some(workspace_id) = self.selected_workspace_id() else {
            return false;
        };
        if self.focused().is_some_and(|id| self.is_covering(id)) {
            return false;
        }
        // strip grows from its first column rather than around a master
        if self.workspace(workspace_id).map(|record| record.layout) == Some(LayoutKind::Scrolling) {
            debug!("focus_master ignored: the workspace is a scrolling strip");
            return false;
        }
        let Some(target) = self.master_focus_target(workspace_id) else {
            debug!("focus_master ignored: the workspace has no other tiled window");
            return false;
        };
        self.focus_and_reveal(target)
    }

    /// the most recent master, or the most recent stack member when a master
    /// holds focus
    fn master_focus_target(&self, workspace_id: WorkspaceRef) -> Option<ViewId> {
        let (masters, stack) = self.master_area_split(workspace_id);
        if self.focused().is_some_and(|id| masters.contains(&id)) {
            return self.most_recent(stack.into_iter());
        }
        self.most_recent(masters.into_iter())
    }

    /// a workspace's normal tiled windows, split into its master area and its stack
    pub(super) fn master_area_split(
        &self,
        workspace_id: WorkspaceRef,
    ) -> (Vec<ViewId>, Vec<ViewId>) {
        let tiles = self.laid_out_tiles(workspace_id);
        let masters = self.master_area_len(workspace_id, tiles.len());
        let (master_area, stack) = tiles.split_at(masters);
        let normal = |ids: &[ViewId]| {
            ids.iter()
                .copied()
                .filter(|id| self.is_normal_tiled_participant(*id))
                .collect::<Vec<_>>()
        };
        (normal(master_area), normal(stack))
    }

    /// what a rotation moves: whole columns on a strip, single slots elsewhere
    fn rotation_groups(&mut self, workspace_id: WorkspaceRef) -> Vec<(usize, usize)> {
        if self.workspace(workspace_id).map(|record| record.layout) == Some(LayoutKind::Scrolling) {
            return self
                .column_runs(workspace_id)
                .into_iter()
                .map(|run| (run.start, run.end))
                .collect();
        }
        let Some(workspace) = self.workspace(workspace_id) else {
            return Vec::new();
        };
        workspace
            .tiled_order
            .clone()
            .into_iter()
            .enumerate()
            .filter(|(_, id)| self.is_normal_tiled_participant(*id))
            .map(|(index, _)| (index, index))
            .collect()
    }
}

/// rolls whole spans of order among themselves by one
fn rotate_groups<T: Copy>(
    order: &mut [T],
    groups: &[(usize, usize)],
    direction: CycleDirection,
) -> bool {
    if groups.len() < 2 {
        return false;
    }
    let mut spans: Vec<Vec<T>> = Vec::with_capacity(groups.len());
    for (start, end) in groups {
        let Some(span) = order.get(*start..=*end) else {
            return false;
        };
        spans.push(span.to_vec());
    }
    match direction {
        CycleDirection::Next => spans.rotate_left(1),
        CycleDirection::Previous => spans.rotate_right(1),
    }
    // a loose index keeps its place among the spans
    let mut rewritten = Vec::with_capacity(order.len());
    let mut index = 0;
    let mut span = 0;
    while let Some(entry) = order.get(index) {
        match (groups.get(span), spans.get(span)) {
            (Some((start, end)), Some(rolled)) if *start == index => {
                rewritten.extend_from_slice(rolled);
                index = end + 1;
                span += 1;
            }
            _ => {
                rewritten.push(*entry);
                index += 1;
            }
        }
    }
    // overlapping spans would drop entries, leave the order alone instead
    if rewritten.len() != order.len() {
        return false;
    }
    order.copy_from_slice(&rewritten);
    true
}

#[cfg(test)]
mod tests {
    use super::{CycleDirection, rotate_groups};
    use crate::desktop::{DesktopState, OutputDescriptor, ViewId};
    use crate::layout::LayoutRect;
    use sweets_config::LayoutKind;

    fn desktop_with_output() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        desktop
    }

    fn mapped(desktop: &mut DesktopState) -> ViewId {
        let id = desktop
            .create_view(false)
            .unwrap_or_else(|| panic!("a view id is available"));
        assert!(desktop.map_view(id));
        id
    }

    #[test]
    fn rotating_rolls_the_order_and_leaves_focus_and_dormant_windows_alone() {
        for layout in LayoutKind::ALL {
            if layout == LayoutKind::Scrolling {
                // strip rotation moves whole columns, covered by its own tests
                continue;
            }
            let mut desktop = desktop_with_output();
            desktop.set_layout(layout);
            let first = mapped(&mut desktop);
            // lone tile has nothing to roll against
            assert!(!desktop.rotate_stack(CycleDirection::Next));
            let second = mapped(&mut desktop);
            let third = mapped(&mut desktop);
            assert_eq!(desktop.tiled_order(), vec![third, second, first]);

            assert!(desktop.rotate_stack(CycleDirection::Next));
            assert_eq!(desktop.tiled_order(), vec![second, first, third]);
            assert_eq!(desktop.focused(), Some(third), "rotation moved focus");
            assert!(desktop.rotate_stack(CycleDirection::Previous));
            assert_eq!(desktop.tiled_order(), vec![third, second, first]);

            // a minimized window keeps its place while the rest roll past it
            assert!(desktop.set_minimized(second, true));
            assert!(desktop.rotate_stack(CycleDirection::Next));
            assert!(desktop.set_minimized(second, false));
            assert_eq!(desktop.tiled_order(), vec![first, second, third]);

            // floating window has no tiled slot to roll from
            assert!(desktop.focus(second));
            assert!(desktop.set_view_floating(second, true, (200, 100)));
            assert!(!desktop.rotate_stack(CycleDirection::Next));
        }
    }

    #[test]
    fn order_moves_swap_the_focused_tile_with_wrap_and_leave_focus_alone() {
        for layout in LayoutKind::ALL {
            if layout == LayoutKind::Scrolling {
                continue;
            }
            let mut desktop = desktop_with_output();
            desktop.set_layout(layout);
            let first = mapped(&mut desktop);
            assert!(!desktop.move_cycled_tile(CycleDirection::Next));
            let second = mapped(&mut desktop);
            let third = mapped(&mut desktop);
            assert_eq!(desktop.tiled_order(), vec![third, second, first]);
            assert!(desktop.move_cycled_tile(CycleDirection::Next));
            assert_eq!(desktop.tiled_order(), vec![second, third, first]);
            assert_eq!(desktop.focused(), Some(third));
            assert!(desktop.move_cycled_tile(CycleDirection::Previous));
            assert_eq!(desktop.tiled_order(), vec![third, second, first]);
            assert!(desktop.move_cycled_tile(CycleDirection::Previous));
            assert_eq!(desktop.tiled_order(), vec![first, second, third]);
            assert_eq!(desktop.focused(), Some(third));
            assert!(desktop.set_minimized(second, true));
            assert!(desktop.move_cycled_tile(CycleDirection::Next));
            assert!(desktop.set_minimized(second, false));
            assert_eq!(
                desktop.tiled_order(),
                vec![third, second, first],
                "dormant entries stay between exchanged flat participants"
            );
            assert!(desktop.focus(second));
            assert!(desktop.set_view_floating(second, true, (200, 100)));
            assert!(!desktop.move_cycled_tile(CycleDirection::Next));
        }
    }

    #[test]
    fn order_move_refuses_a_covering_focused_window() {
        let mut desktop = desktop_with_output();
        let first = mapped(&mut desktop);
        let second = mapped(&mut desktop);
        assert!(desktop.set_maximized(second, true));
        assert!(!desktop.move_cycled_tile(CycleDirection::Next));
        assert_eq!(desktop.tiled_order(), vec![second, first]);
    }

    #[test]
    fn focus_master_reaches_the_master_and_then_its_most_recent_stack_member() {
        let mut desktop = desktop_with_output();
        let first = mapped(&mut desktop);
        // lone master has no stack to hand focus back to
        assert!(!desktop.focus_master());
        let second = mapped(&mut desktop);
        let third = mapped(&mut desktop);
        assert_eq!(desktop.tiled_order(), vec![third, second, first]);

        // focused master hands focus to the stack member it saw last
        assert!(desktop.focus_master());
        assert_eq!(desktop.focused(), Some(second));
        assert!(desktop.focus_master());
        assert_eq!(desktop.focused(), Some(third));

        // a floating window still reaches the master under it
        assert!(desktop.focus(first));
        assert!(desktop.set_view_floating(first, true, (200, 100)));
        assert!(desktop.focus_master());
        assert_eq!(desktop.focused(), Some(third));

        // strip grows from its first column instead
        assert!(desktop.set_layout(LayoutKind::Scrolling));
        assert!(desktop.focus(second));
        assert!(!desktop.focus_master());
    }

    #[test]
    fn rotating_moves_whole_spans_and_leaves_loose_entries_in_place() {
        let mut order = ['a', 'b', 'x', 'c', 'd', 'e', 'f'];
        let groups = [(0, 1), (3, 3), (4, 6)];
        assert!(rotate_groups(&mut order, &groups, CycleDirection::Next));
        assert_eq!(order, ['c', 'x', 'd', 'e', 'f', 'a', 'b']);

        let mut back = order;
        assert!(rotate_groups(
            &mut back,
            &[(0, 0), (2, 4), (5, 6)],
            CycleDirection::Previous
        ));
        assert_eq!(back, ['a', 'b', 'x', 'c', 'd', 'e', 'f']);
    }

    #[test]
    fn a_lone_span_has_nothing_to_roll_against() {
        let mut order = ['a', 'b'];
        assert!(!rotate_groups(&mut order, &[(0, 1)], CycleDirection::Next));
        assert!(!rotate_groups(&mut order, &[], CycleDirection::Next));
        assert_eq!(order, ['a', 'b']);
    }
}
