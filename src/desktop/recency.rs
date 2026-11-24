//! global focus recency

use std::time::{Duration, Instant};

use sweets_config::RecentWindowsScope;

use super::{DesktopState, ViewId};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct FocusMark(u64);

/// a focus that has not yet earned its place in the recency order
#[derive(Clone, Copy)]
pub(super) struct PendingFocus {
    view: ViewId,
    since: Instant,
    restore: Option<FocusMark>,
    input_seen: bool,
}

impl DesktopState {
    pub(crate) fn can_focus(&self, id: ViewId) -> bool {
        self.is_focusable(id)
    }

    pub(crate) fn record_focus_input(&mut self) {
        if let Some(pending) = self.pending_focus.as_mut() {
            pending.input_seen = true;
        }
    }

    /// retains an explicit ancestor-tab choice when focus immediately passes to its dialog
    pub(super) fn retain_focus_choice(&mut self, id: ViewId) {
        if self.pending_focus.is_some_and(|pending| pending.view == id) {
            self.pending_focus = None;
        }
    }

    pub(crate) fn retain_departing_focus(&mut self) {
        if let Some(current) = self.focused() {
            self.open_focus_debounce(current, Instant::now());
            self.retain_focus_choice(current);
        }
    }

    /// replaces the delay a focus must survive to be recorded
    pub(crate) fn replace_focus_debounce(&mut self, debounce: Duration) -> bool {
        if self.focus_debounce == debounce {
            return false;
        }
        self.focus_debounce = debounce;
        true
    }

    /// windows in most-recently-used order, newest first
    #[cfg(test)]
    pub(crate) fn recent_views(&self) -> Vec<ViewId> {
        self.recent_views_in(RecentWindowsScope::All)
    }

    /// windows in most-recently-used order inside one switcher scope
    pub(crate) fn recent_views_in(&self, scope: RecentWindowsScope) -> Vec<ViewId> {
        let includes = |id| self.is_focusable(id) && self.view_is_in_recent_scope(id, scope);
        let focused = self.focused().filter(|id| includes(*id));
        let mut candidates = self
            .views
            .iter()
            .filter(|view| includes(view.id))
            .filter(|view| Some(view.id) != focused)
            .map(|view| (view.focus_mark, view.id))
            .collect::<Vec<_>>();
        candidates.sort_unstable_by(|left, right| {
            right.0.cmp(&left.0).then_with(|| left.1.0.cmp(&right.1.0))
        });
        focused
            .into_iter()
            .chain(candidates.into_iter().map(|(_, id)| id))
            .collect()
    }

    pub(crate) fn view_is_in_recent_scope(&self, id: ViewId, scope: RecentWindowsScope) -> bool {
        let Some(workspace) = self.workspace_for_view(id) else {
            return false;
        };
        match scope {
            RecentWindowsScope::All => true,
            RecentWindowsScope::Workspace => self.selected_workspace_id() == Some(workspace),
            RecentWindowsScope::Monitor => {
                let Some(selected) = self.selected_output else {
                    return false;
                };
                let home = workspace
                    .numbered()
                    .and_then(|workspace| self.numbered_workspace_owner(workspace))
                    .or_else(|| self.output_id_for_workspace(workspace));
                home == Some(selected)
            }
        }
    }

    pub(crate) fn compare_focus_recency(&self, left: ViewId, right: ViewId) -> std::cmp::Ordering {
        (Some(right) == self.focused())
            .cmp(&(Some(left) == self.focused()))
            .then_with(|| self.focus_mark(right).cmp(&self.focus_mark(left)))
            .then_with(|| left.number().cmp(&right.number()))
    }

    /// views assigned to one workspace, most recently focused first. Callers
    /// filter it; it is an ordering rather than a membership answer
    pub(super) fn recent_in_workspace(&self, workspace: super::WorkspaceRef) -> Vec<ViewId> {
        let mut candidates = self
            .views
            .iter()
            .filter(|view| view.workspace == workspace)
            .map(|view| (view.focus_mark, view.id))
            .collect::<Vec<_>>();
        candidates.sort_unstable_by(|left, right| {
            right.0.cmp(&left.0).then_with(|| left.1.0.cmp(&right.1.0))
        });
        candidates.into_iter().map(|(_, id)| id).collect()
    }

    /// the most recently focused of `candidates`, which are given in the order
    /// to fall back on when none of them has ever been focused
    pub(super) fn most_recent(&self, candidates: impl Iterator<Item = ViewId>) -> Option<ViewId> {
        candidates
            .enumerate()
            .max_by_key(|(index, id)| (self.focus_mark(*id), std::cmp::Reverse(*index)))
            .map(|(_, id)| id)
    }

    /// the mark used by layout, including a provisional focus
    pub(super) fn focus_mark(&self, id: ViewId) -> Option<FocusMark> {
        self.view(id).and_then(|view| view.focus_mark)
    }

    /// the last settled mark, even while another focus on this view is pending
    pub(crate) fn focus_recency(&self, id: ViewId) -> Option<u64> {
        match self.pending_focus {
            Some(pending) if pending.view == id => pending.restore,
            _ => self.focus_mark(id),
        }
        .map(|mark| mark.0)
    }

    /// opens a debounce window for a newly focused view, committing or
    /// discarding whichever focus the previous one opened
    pub(super) fn open_focus_debounce(&mut self, id: ViewId, now: Instant) {
        if self.pending_focus.is_some_and(|pending| pending.view == id) {
            return;
        }
        self.settle_pending_focus(now);
        let restore = self.focus_mark(id);
        self.pending_focus = Some(PendingFocus {
            view: id,
            since: now,
            restore,
            input_seen: false,
        });
        // a pending focus provisionally leads the order, so an interrupted
        // crossing that is never committed cannot leave the view ranked above
        // the window the user actually came from
        let mark = self.next_focus_mark();
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.focus_mark = Some(mark);
        }
    }

    /// commits the pending focus if it earned its place, and rolls it back
    /// otherwise
    pub(super) fn settle_pending_focus(&mut self, now: Instant) {
        let Some(pending) = self.pending_focus.take() else {
            return;
        };
        let qualified = pending.input_seen
            || now.saturating_duration_since(pending.since) >= self.focus_debounce;
        let mark = qualified.then(|| self.next_focus_mark());
        if let Some(view) = self.views.iter_mut().find(|view| view.id == pending.view) {
            view.focus_mark = mark.or(pending.restore);
        }
    }

    /// forgets a destroyed view's debounce so a reused slot cannot inherit it
    /// view IDs are never reused, so the mark itself needs no cleanup
    pub(super) fn forget_pending_focus(&mut self, id: ViewId) {
        if self.pending_focus.is_some_and(|pending| pending.view == id) {
            self.pending_focus = None;
        }
    }

    fn next_focus_mark(&mut self) -> FocusMark {
        let mark = FocusMark(self.next_focus_mark);
        self.next_focus_mark = self.next_focus_mark.saturating_add(1);
        mark
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use crate::{
        desktop::{
            DEFAULT_WORKSPACE, DesktopState, Direction, OutputDescriptor, ViewId, WorkspaceId,
        },
        layout::LayoutRect,
    };
    use sweets_config::RecentWindowsScope;

    fn workspace(number: u8) -> WorkspaceId {
        WorkspaceId::from_number(number).unwrap_or(DEFAULT_WORKSPACE)
    }

    fn desktop_with_views() -> (DesktopState, [ViewId; 3]) {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let views = [(); 3].map(|()| {
            let id = desktop.create_view(false).unwrap_or(ViewId(0));
            assert!(desktop.map_view(id));
            id
        });
        (desktop, views)
    }

    fn two_output_desktop() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (1000, 800))),
            OutputDescriptor::test("right", LayoutRect::new((1000, 0), (1000, 800))),
        ]);
        desktop
    }

    #[test]
    fn a_brief_crossing_is_skipped_unless_the_window_received_input() {
        let (mut desktop, [first, second, third]) = desktop_with_views();
        assert!(desktop.focus(first));
        assert!(desktop.replace_focus_debounce(Duration::from_millis(500)));
        let start = Instant::now();

        assert!(desktop.focus(second));
        assert_eq!(desktop.recent_views(), vec![second, third, first]);

        let before = desktop.focus_recency(first);
        desktop.open_focus_debounce(first, start);
        assert_eq!(desktop.focus_recency(first), before);
        desktop.settle_pending_focus(start + Duration::from_millis(900));
        let settled = desktop.focus_recency(first);
        assert!(settled > before);
        assert_eq!(desktop.recent_views(), vec![second, first, third]);

        desktop.open_focus_debounce(first, start);
        desktop.settle_pending_focus(start);
        assert_eq!(desktop.focus_recency(first), settled);

        // brief again, but the user typed into it, which counts immediately
        let before_input = desktop.focus_recency(third);
        desktop.open_focus_debounce(third, start);
        desktop.record_focus_input();
        desktop.settle_pending_focus(start + Duration::from_millis(100));
        assert!(desktop.focus_recency(third) > before_input);
        assert_eq!(desktop.recent_views(), vec![second, third, first]);
    }

    #[test]
    fn the_focused_window_leads_even_when_a_workspace_switch_chose_it() {
        let (mut desktop, [first, second, third]) = desktop_with_views();
        assert!(desktop.move_focused_to_workspace(workspace(2), true));
        assert!(desktop.switch_workspace(workspace(1)));
        assert_eq!(desktop.focused(), Some(second));

        assert_eq!(desktop.recent_views(), vec![second, third, first]);
    }

    #[test]
    fn recency_skips_windows_the_user_cannot_see_and_forgets_destroyed_ones() {
        let (mut desktop, [first, second, third]) = desktop_with_views();

        assert!(desktop.set_minimized(second, true));
        assert_eq!(desktop.recent_views(), vec![third, first]);
        assert!(desktop.set_minimized(second, false));

        assert!(desktop.remove_view(third));
        assert!(!desktop.recent_views().contains(&third));
        desktop.settle_pending_focus(Instant::now());
        assert_eq!(desktop.recent_views().first().copied(), desktop.focused());
    }

    #[test]
    fn workspace_scope_includes_a_pin_carried_onto_the_selected_workspace() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let pinned = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(pinned));
        assert!(desktop.set_view_pinned(pinned, true).changed());
        assert!(desktop.switch_workspace(workspace(2)));
        let local = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(local));

        assert_eq!(
            desktop.recent_views_in(RecentWindowsScope::Workspace),
            vec![local, pinned]
        );
    }

    #[test]
    fn monitor_scope_uses_a_hidden_shared_workspaces_home_output() {
        let mut desktop = two_output_desktop();
        let visible = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(visible));
        assert!(desktop.switch_workspace(workspace(3)));
        let hidden_same_monitor = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(hidden_same_monitor));
        assert!(desktop.switch_workspace(workspace(1)));
        assert!(desktop.focus_output(Direction::Right));
        let other_monitor = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(other_monitor));
        assert!(desktop.focus_output(Direction::Left));

        assert_eq!(
            desktop.recent_views_in(RecentWindowsScope::Monitor),
            vec![visible, hidden_same_monitor]
        );
    }
}
