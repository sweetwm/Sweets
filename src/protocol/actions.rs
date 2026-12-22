use smithay::backend::input::InputTime;

use crate::desktop::{
    ColumnCenter, ColumnMove, ColumnSide, ColumnSizing, CycleDirection, Direction,
    LayoutResetScope, OutputMoveWorkspace, ResizeAxis, ResizeDirection, ViewId, WorkspaceId,
};
use crate::shell::{CloseOutcome, CoverPolicy, ShellState};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use sweets_config::{
    FocusUrgentFallback, FocusWindowMode, RecentWindowsFilter, RecentWindowsScope,
    RecentWindowsSelection,
};
use tracing::debug;

use super::State;
use super::pointer_extensions::PointerSuspension;

impl State {
    pub(crate) fn toggle_focused_opacity(&mut self) -> bool {
        if self.is_session_locked() {
            return false;
        }
        let changed = self.shell.toggle_focused_opacity();
        self.redraw_requested |= changed;
        changed
    }

    /// a valid reload clears runtime opacity requests even when the file is unchanged
    pub(crate) fn clear_opacity_overrides(&mut self) -> bool {
        let changed = self.shell.clear_opacity_overrides();
        self.redraw_requested |= changed;
        changed
    }

    pub(crate) fn close_focused_window(&mut self) -> CloseOutcome {
        if self.is_session_locked() {
            return CloseOutcome::Locked;
        }
        let outcome = self.shell.close_focused();
        if let CloseOutcome::Sent(id) = outcome {
            self.ping_view_owner(id);
        }
        outcome
    }

    pub(crate) fn close_view(&mut self, id: ViewId) -> CloseOutcome {
        if self.is_session_locked() {
            return CloseOutcome::Locked;
        }
        let outcome = self.shell.close_toplevel_by_id(id);
        if let CloseOutcome::Sent(id) = outcome {
            self.ping_view_owner(id);
        }
        outcome
    }

    pub(crate) fn close_toplevel_surface(&mut self, surface: &WlSurface) {
        if let CloseOutcome::Sent(id) = self.shell.close_toplevel(surface) {
            self.ping_view_owner(id);
        }
    }

    pub(crate) fn focus_view(&mut self, id: ViewId, cover: CoverPolicy) -> bool {
        self.focus_view_prepared(id, cover, |_| {})
    }

    fn focus_view_prepared(
        &mut self,
        id: ViewId,
        cover: CoverPolicy,
        prepare: impl FnOnce(&mut ShellState),
    ) -> bool {
        if self.is_session_locked() {
            return false;
        }
        if cover == crate::shell::CoverPolicy::Exit
            && let Some(name) = self.shell.hidden_scratchpad_name(id)
            && !self.scratchpad_action_admitted(&name, sweets_config::ScratchpadAction::Show)
        {
            return false;
        }
        prepare(&mut self.shell);
        let (managed, change) = self.shell.activate_toplevel_by_id(id, cover);
        if !managed {
            return false;
        }
        let focus_changed = change.is_some();
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        if focus_changed {
            self.follow_focused_toplevel();
        }
        self.redraw_requested = true;
        true
    }

    pub(crate) fn cycle_focus(&mut self, direction: CycleDirection) {
        if self.is_session_locked() {
            return;
        }
        self.layers.clear_on_demand_focus();
        let change = self.shell.cycle_focus(direction);
        let focus_changed = change.is_some();
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        if focus_changed {
            self.follow_focused_toplevel();
        }
    }

    pub(crate) fn focus_last(&mut self, selection: Option<RecentWindowsSelection>) {
        if self.is_session_locked() {
            debug!("focus_last refused: session is locked");
            return;
        }
        let selection = selection.unwrap_or(RecentWindowsSelection {
            scope: RecentWindowsScope::Workspace,
            filter: RecentWindowsFilter::None,
        });
        let target = self.shell.previous_focus_target(selection);
        if target.is_none() {
            debug!(
                ?selection,
                "focus_last refused: no eligible previous window"
            );
        }
        if selection.scope != RecentWindowsScope::Workspace {
            if let Some(target) = target
                && !self.focus_view_prepared(
                    target,
                    CoverPolicy::Exit,
                    ShellState::retain_departing_focus,
                )
            {
                debug!(
                    ?target,
                    "focus_last refused: previous window activation failed"
                );
            }
            return;
        }
        self.focus_local_window(target);
    }

    pub(crate) fn focus_window_mode(&mut self, selection: FocusWindowMode) {
        if self.is_session_locked() {
            debug!(
                ?selection,
                "focus by window mode refused: session is locked"
            );
            return;
        }
        let Some(target) = self.shell.focus_mode_target(selection) else {
            debug!(
                ?selection,
                "focus by window mode skipped: no eligible focus change"
            );
            return;
        };
        self.focus_local_window(Some(target));
    }

    fn focus_local_window(&mut self, target: Option<ViewId>) {
        self.layers.clear_on_demand_focus();
        let change = self.shell.focus_local_window(target);
        let focus_changed = change.is_some();
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        if focus_changed {
            self.follow_focused_toplevel();
        }
    }

    pub(crate) fn focus_urgent(&mut self, fallback: FocusUrgentFallback) {
        if self.is_session_locked() {
            debug!("focus_urgent refused: session is locked");
            return;
        }
        if let Some(target) = self.shell.urgent_focus_target() {
            if self.focus_view(target, crate::shell::CoverPolicy::Exit) {
                debug!(?target, "focus_urgent activated an urgent window");
            } else {
                debug!(
                    ?target,
                    "focus_urgent refused: urgent window activation failed"
                );
            }
        } else if fallback == FocusUrgentFallback::Last {
            debug!("focus_urgent falling back to focus_last");
            self.focus_last(None);
        } else {
            debug!("focus_urgent refused: no urgent window");
        }
    }

    pub(crate) fn swap_with_master(&mut self) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.swap_with_master();
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    /// rolls the focused workspace's tiled order by one
    pub(crate) fn rotate_stack(&mut self, direction: CycleDirection) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.rotate_stack(direction);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    /// exchanges the focused tile or column with its next layout order neighbour
    pub(crate) fn move_cycled_tile(&mut self, direction: CycleDirection) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.move_cycled_tile(direction);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    /// focuses the master slot, or its stack when the master already has focus
    pub(crate) fn focus_master(&mut self) {
        if self.is_session_locked() {
            return;
        }
        self.layers.clear_on_demand_focus();
        let change = self.shell.focus_master();
        let focus_changed = change.is_some();
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        if focus_changed {
            self.follow_focused_toplevel();
        }
    }

    pub(crate) fn group_toggle(&mut self) -> bool {
        self.change_group(crate::shell::ShellState::group_toggle)
    }
    pub(crate) fn group_lock_toggle(&mut self) -> bool {
        self.change_group(crate::shell::ShellState::group_lock_toggle)
    }
    pub(crate) fn set_group_tab_bar(&mut self, action: sweets_config::TabBarAction) -> bool {
        self.change_group(|shell| shell.set_group_tab_bar(action))
    }
    pub(crate) fn group_leave(&mut self) -> bool {
        self.change_group(crate::shell::ShellState::group_leave)
    }
    pub(crate) fn group_join(&mut self, direction: Direction) -> bool {
        self.change_group(|shell| shell.group_join(direction))
    }
    pub(crate) fn move_tab(&mut self, direction: CycleDirection) -> bool {
        self.change_group(|shell| shell.move_tab(direction))
    }
    fn change_group(&mut self, change: impl FnOnce(&mut crate::shell::ShellState) -> bool) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = change(&mut self.shell);
        if changed {
            self.repair_pointer();
            self.sync_workspace_protocol();
            self.sync_surface_output_membership();
            self.redraw_requested = true;
        }
        changed
    }
    pub(crate) fn select_tab(&mut self, selection: crate::desktop::TabSelection) {
        if self.is_session_locked() {
            return;
        }
        self.layers.clear_on_demand_focus();
        let change = self.shell.select_tab(selection);
        let focus_changed = change.is_some();
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        if focus_changed {
            self.follow_focused_toplevel();
        }
        self.redraw_requested = true;
    }

    /// joins the focused window to neighbouring column or moves it out of its own
    pub(crate) fn consume_or_expel(&mut self, side: ColumnSide) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.consume_or_expel(side);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    /// changes the focused scrolling column or slot size
    pub(crate) fn size_column(&mut self, sizing: ColumnSizing) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.size_column(sizing);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    /// moves the focused windows column along its strip
    pub(crate) fn move_column(&mut self, movement: ColumnMove) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.move_column(movement);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn focus_column(&mut self, target: sweets_config::ColumnTarget) {
        if self.is_session_locked() {
            return;
        }
        if let Some(id) = self.shell.column_focus_target(target) {
            self.focus_view(id, crate::shell::CoverPolicy::Keep);
        }
    }

    pub(crate) fn center_windows(&mut self, target: ColumnCenter) -> bool {
        if self.is_session_locked() {
            debug!(?target, "window centering suppressed by session lock");
            return false;
        }
        if target == ColumnCenter::Visible && self.window_grab_active() {
            debug!("visible column centering refused: a window grab is active");
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.center_windows(target);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    /// Moves the focused floating window by a step or to the next edge.
    pub(crate) fn move_focused_floating(
        &mut self,
        direction: Direction,
        target: crate::desktop::FloatingMove,
    ) -> bool {
        if self.is_session_locked() {
            debug!(
                ?direction,
                ?target,
                "floating move suppressed by session lock"
            );
            return false;
        }
        if self.window_grab_active() {
            debug!(
                ?direction,
                ?target,
                "floating move refused an active window grab"
            );
            return false;
        }
        let changed = self.shell.move_focused_floating(direction, target);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn set_focused_floating_geometry(
        &mut self,
        preset: &sweets_config::FloatingGeometryPreset,
    ) -> bool {
        if self.is_session_locked() || self.window_grab_active() {
            debug!("floating geometry preset refused a locked session or active window grab");
            return false;
        }
        let pointer = self.opening_pointer();
        let changed = self.shell.set_focused_floating_geometry(preset, pointer);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn set_view_floating_geometry(
        &mut self,
        id: crate::desktop::ViewId,
        preset: &sweets_config::FloatingGeometryPreset,
    ) -> Result<bool, crate::desktop::FloatingPresetError> {
        let result = if self.is_session_locked() || self.pointer.is_grabbed() {
            Err(crate::desktop::FloatingPresetError::InputOwned)
        } else {
            self.shell.set_view_floating_geometry(id, preset)
        };
        if result == Ok(true) {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        result.inspect_err(|reason| debug!(?id, reason = %reason, "floating geometry IPC refused"))
    }

    pub(crate) fn grow_focused_floating_to_edge(&mut self, direction: Direction) -> bool {
        if self.is_session_locked() {
            debug!(
                ?direction,
                "floating edge growth suppressed by session lock"
            );
            return false;
        }
        if self.window_grab_active() {
            debug!(
                ?direction,
                "floating edge growth refused an active window grab"
            );
            return false;
        }
        let changed = self.shell.grow_focused_floating_to_edge(direction);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    /// resizes the focused floating window one configured step
    pub(crate) fn resize_focused_floating(
        &mut self,
        axis: ResizeAxis,
        direction: ResizeDirection,
    ) -> bool {
        if self.is_session_locked() {
            return false;
        }
        if self.window_grab_active() {
            debug!(
                ?axis,
                ?direction,
                "floating resize refused an active window grab"
            );
            return false;
        }
        let changed = self.shell.resize_focused_floating(axis, direction);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn cycle_master_position(&mut self, direction: CycleDirection) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.cycle_master_position(direction);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn change_master_count(&mut self, change: sweets_config::MasterCountChange) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.change_master_count(change);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn cycle_layout(&mut self, direction: CycleDirection) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.cycle_layout(direction);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn reset_layout(&mut self, scope: LayoutResetScope) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.reset_layout(scope);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn change_gaps(
        &mut self,
        target: sweets_config::GapsTarget,
        direction: ResizeDirection,
    ) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.change_gaps(target, direction);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn toggle_gaps(&mut self) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.toggle_gaps();
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn set_layout(&mut self, layout: sweets_config::LayoutKind) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let changed = self.shell.set_layout(layout);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn focus_direction(&mut self, direction: Direction) {
        if self.is_session_locked() {
            return;
        }
        self.layers.clear_on_demand_focus();
        let outcome = self.shell.focus_direction(direction);
        let focus_changed = outcome.focus.is_some();
        self.apply_keyboard_focus(outcome.focus);
        self.redraw_requested |= outcome.moved;
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        if focus_changed {
            self.follow_focused_toplevel();
        }
    }

    pub(crate) fn focus_or_workspace(&mut self, direction: Direction) {
        if self.is_session_locked() {
            return;
        }
        self.layers.clear_on_demand_focus();
        let outcome = self.shell.focus_direction(direction);
        let focus_changed = outcome.focus.is_some();
        self.apply_keyboard_focus(outcome.focus);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.redraw_requested |= outcome.moved;
        if outcome.moved {
            if focus_changed {
                self.follow_focused_toplevel();
            }
            return;
        }
        self.switch_relative_workspace(direction.workspace_cycle());
    }

    pub(crate) fn focus_output_target(&mut self, selector: &sweets_config::MonitorSelector) {
        if self.is_session_locked() {
            return;
        }
        let Some(name) = self.shell.output_matching(selector) else {
            debug!(
                ?selector,
                "output focus ignored: no matching enabled monitor"
            );
            return;
        };
        let name = name.to_owned();
        debug!(?selector, output = name, "output focus selector resolved");
        self.focus_output_named(&name);
    }

    pub(crate) fn focus_output_named(&mut self, name: &str) -> bool {
        if self.is_session_locked() {
            return false;
        }
        if !self.output_is_powered(name) {
            debug!(
                output = name,
                "output focus ignored: monitor is powered off"
            );
            return false;
        }
        if self.selected_output_name() == Some(name) {
            debug!(
                output = name,
                "output focus ignored: monitor is already selected"
            );
            return false;
        }
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let change = self.shell.focus_output_named(name);
        let focus_changed = change.is_some();
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        if focus_changed {
            self.follow_focused_toplevel();
        }
        self.redraw_requested = true;
        self.selected_output_name() == Some(name) || focus_changed
    }

    pub(crate) fn focus_output(&mut self, direction: Direction) {
        if self.is_session_locked() {
            return;
        }
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let change = self.shell.focus_output(direction);
        let focus_changed = change.is_some();
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        if focus_changed {
            self.follow_focused_toplevel();
        }
        self.redraw_requested = true;
    }

    /// focuses the next or previous monitor
    pub(crate) fn cycle_output_focus(&mut self, direction: CycleDirection) {
        if self.is_session_locked() {
            return;
        }
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let change = self.shell.cycle_output_focus(direction);
        let focus_changed = change.is_some();
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        if focus_changed {
            self.follow_focused_toplevel();
        }
        self.redraw_requested = true;
    }

    pub(crate) fn move_focused(&mut self, direction: Direction, workspace_follow: Option<bool>) {
        if self.is_session_locked() {
            debug!(?direction, "directional move refused: session is locked");
            return;
        }
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let outcome = self.shell.move_focused(direction, workspace_follow);
        let switched = outcome.as_ref().is_some_and(|outcome| outcome.switched);
        if let Some(outcome) = outcome {
            self.apply_keyboard_focus(outcome.focus);
            self.sync_workspace_protocol();
            self.sync_surface_output_membership();
            self.repair_pointer();
            self.redraw_requested = true;
        }
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        if switched {
            self.follow_workspace();
        }
    }

    pub(crate) fn resize_focused(&mut self, axis: ResizeAxis, direction: ResizeDirection) -> bool {
        if self.is_session_locked() {
            return false;
        }
        let changed = self.shell.resize_focused(axis, direction);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn toggle_focused_floating(&mut self) {
        if self.is_session_locked() {
            return;
        }
        if self.shell.toggle_focused_floating() {
            self.repair_pointer();
            self.redraw_requested = true;
        }
    }

    pub(crate) fn toggle_open_as_floating(&mut self) {
        if !self.is_session_locked() {
            self.shell.toggle_open_as_floating();
        }
    }

    pub(crate) fn toggle_all_floating(&mut self) {
        if self.is_session_locked() {
            return;
        }
        if self.shell.toggle_all_floating() {
            self.repair_pointer();
            self.redraw_requested = true;
        }
    }

    pub(crate) fn reorder_focused_floating(
        &mut self,
        direction: crate::desktop::FloatingStackDirection,
    ) -> Result<bool, crate::desktop::FloatingStackRefusal> {
        if self.is_session_locked() {
            tracing::debug!(?direction, "floating stack move suppressed by session lock");
            return Err(crate::desktop::FloatingStackRefusal::Locked);
        }
        let changed = self.shell.reorder_focused_floating(direction)?;
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        Ok(changed)
    }

    pub(crate) fn toggle_focused_stacking(&mut self, class: crate::desktop::StackingClass) {
        if self.is_session_locked() {
            return;
        }
        if self.shell.toggle_focused_stacking(class) {
            self.repair_pointer();
            self.redraw_requested = true;
        }
    }

    pub(crate) fn clear_stacking_overrides(&mut self) -> bool {
        let changed = self.shell.clear_stacking_overrides();
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn clear_gaps_overrides(&mut self) -> bool {
        let changed = self.shell.clear_gaps_overrides();
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn selected_output_name(&self) -> Option<&str> {
        self.shell.selected_output_name()
    }

    pub(crate) fn output_matching(
        &self,
        selector: &sweets_config::MonitorSelector,
    ) -> Option<&str> {
        self.shell.output_matching(selector)
    }

    /// toggles the focused view's pin
    pub(crate) fn toggle_focused_pin(&mut self) {
        if self.is_session_locked() {
            return;
        }
        self.redraw_requested |= self.shell.toggle_focused_pin();
    }

    /// returns no outcome while secure lock suppresses the request
    pub(crate) fn set_view_pinned(
        &mut self,
        id: ViewId,
        pinned: bool,
    ) -> Option<crate::desktop::PinOutcome> {
        if self.is_session_locked() {
            return None;
        }
        let outcome = self.shell.set_view_pinned(id, pinned);
        self.redraw_requested |= outcome.changed();
        Some(outcome)
    }

    pub(crate) fn set_view_urgent(&mut self, id: ViewId, urgent: bool) -> bool {
        let changed = self.shell.set_view_urgent(id, urgent);
        if changed {
            self.sync_workspace_protocol();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn set_view_floating(&mut self, id: ViewId, floating: bool) -> bool {
        if self.is_session_locked() {
            return false;
        }
        let changed = self.shell.set_toplevel_floating(id, floating);
        if changed {
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn set_view_fullscreen(&mut self, id: ViewId, fullscreen: bool) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let (changed, focus) = self.shell.set_toplevel_fullscreen_by_id(id, fullscreen);
        self.apply_keyboard_focus(focus);
        self.sync_foreign_toplevel_protocol();
        if changed {
            self.sync_workspace_protocol();
            self.sync_surface_output_membership();
            self.repair_popup_grab();
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn set_view_maximized(&mut self, id: ViewId, maximized: bool) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let (changed, focus) = self.shell.set_toplevel_maximized_by_id(id, maximized);
        self.apply_keyboard_focus(focus);
        self.sync_foreign_toplevel_protocol();
        if changed {
            self.sync_workspace_protocol();
            self.sync_surface_output_membership();
            self.repair_popup_grab();
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn set_view_minimized(&mut self, id: ViewId, minimized: bool) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.cancel_window_grab();
        let (changed, focus) = self.shell.set_toplevel_minimized_by_id(id, minimized);
        self.apply_keyboard_focus(focus);
        self.sync_foreign_toplevel_protocol();
        if changed {
            self.sync_workspace_protocol();
            self.sync_surface_output_membership();
            self.repair_popup_grab();
            self.repair_pointer();
            self.redraw_requested = true;
        }
        changed
    }

    pub(crate) fn toggle_focused_fullscreen(&mut self) {
        if self.is_session_locked() {
            return;
        }
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let (changed, focus) = self.shell.toggle_focused_fullscreen();
        if !changed {
            return;
        }
        self.apply_keyboard_focus(focus);
        self.sync_foreign_toplevel_protocol();
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn toggle_focused_windowed_fullscreen(&mut self) {
        if self.is_session_locked() {
            return;
        }
        // only the conversion out of real fullscreen moves the view, so only it
        // takes the grab away from the user.
        if self.shell.focused_is_fullscreen() {
            self.cancel_window_grab();
        }
        let (outcome, focus) = self.shell.toggle_focused_windowed_fullscreen();
        if outcome == crate::shell::WindowedFullscreen::Unchanged {
            return;
        }
        self.apply_keyboard_focus(focus);
        if outcome == crate::shell::WindowedFullscreen::LeftFullscreen {
            self.sync_foreign_toplevel_protocol();
            self.sync_workspace_protocol();
            self.sync_surface_output_membership();
            self.repair_popup_grab();
            self.repair_pointer();
            self.redraw_requested = true;
        }
    }

    pub(crate) fn toggle_focused_maximized(&mut self) {
        if self.is_session_locked() {
            return;
        }
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let (changed, focus) = self.shell.toggle_focused_maximized();
        if !changed {
            return;
        }
        self.apply_keyboard_focus(focus);
        self.sync_foreign_toplevel_protocol();
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn minimize_focused(&mut self) {
        if self.is_session_locked() {
            return;
        }
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let (changed, focus) = self.shell.minimize_focused();
        if !changed {
            return;
        }
        self.apply_keyboard_focus(focus);
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn restore_last_minimized(&mut self) {
        if self.is_session_locked() {
            return;
        }
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let (changed, focus) = self.shell.restore_last_minimized();
        if !changed {
            return;
        }
        self.apply_keyboard_focus(focus);
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(in crate::protocol) fn set_toplevel_fullscreen(
        &mut self,
        surface: &WlSurface,
        requested_output: Option<&str>,
        fullscreen: bool,
        force_configure: bool,
    ) {
        if self.is_session_locked() {
            return;
        }
        self.cancel_window_grab_for_surface(surface);
        let (changed, focus) = self.shell.set_toplevel_fullscreen(
            surface,
            requested_output,
            fullscreen,
            force_configure,
        );
        self.apply_keyboard_focus(focus);
        self.sync_foreign_toplevel_protocol();
        if !changed {
            return;
        }
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(in crate::protocol) fn set_toplevel_maximized(
        &mut self,
        surface: &WlSurface,
        maximized: bool,
        force_configure: bool,
    ) {
        if self.is_session_locked() {
            return;
        }
        self.cancel_window_grab_for_surface(surface);
        let (changed, focus) =
            self.shell
                .set_toplevel_maximized(surface, maximized, force_configure);
        self.apply_keyboard_focus(focus);
        self.sync_foreign_toplevel_protocol();
        if !changed {
            return;
        }
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(in crate::protocol) fn set_toplevel_minimized(
        &mut self,
        surface: &WlSurface,
        minimized: bool,
    ) {
        if self.is_session_locked() {
            return;
        }
        self.cancel_window_grab_for_surface(surface);
        let (changed, focus) = self.shell.set_toplevel_minimized(surface, minimized);
        self.apply_keyboard_focus(focus);
        self.sync_foreign_toplevel_protocol();
        if !changed {
            return;
        }
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    /// return the selected output to the workspace it showed before
    pub(crate) fn switch_to_previous_workspace(&mut self) {
        let Some(previous) = self.shell.previous_workspace() else {
            return;
        };
        self.switch_workspace(previous);
    }

    pub(crate) fn switch_relative_workspace(&mut self, direction: CycleDirection) {
        let Some(target) = self.shell.relative_workspace_target(direction) else {
            return;
        };
        self.switch_workspace_with_step(target, Some(direction));
    }

    pub(crate) fn move_focused_to_relative_workspace(
        &mut self,
        direction: CycleDirection,
        follow: Option<bool>,
    ) {
        let Some(target) = self.shell.relative_workspace_target(direction) else {
            return;
        };
        self.move_focused_to_workspace_with_step(target, follow, Some(direction));
    }

    pub(crate) fn selected_output_shows_empty_workspace(&self, workspace: WorkspaceId) -> bool {
        self.shell.selected_output_shows(workspace) && self.shell.selected_workspace_is_empty()
    }

    pub(crate) fn switch_to_empty_workspace(&mut self) {
        if self.is_session_locked() {
            return;
        }
        let Some(target) = self.shell.first_empty_workspace_target() else {
            return;
        };
        if self.shell.selected_output_shows(target) {
            debug!(
                workspace = target.number(),
                "empty workspace switch was already there"
            );
            return;
        }
        self.switch_workspace(target);
    }

    pub(crate) fn move_focused_to_empty_workspace(&mut self, follow: Option<bool>) {
        if self.is_session_locked() {
            return;
        }
        let Some(target) = self.shell.first_empty_workspace_target() else {
            return;
        };
        if self.shell.selected_output_shows(target) {
            debug!(
                workspace = target.number(),
                "empty workspace move was already there"
            );
            return;
        }
        self.move_focused_to_workspace(target, follow);
    }

    pub(crate) fn switch_workspace(&mut self, workspace: WorkspaceId) {
        self.switch_workspace_with_step(workspace, None);
    }

    pub(super) fn switch_workspace_with_step(
        &mut self,
        workspace: WorkspaceId,
        step: Option<CycleDirection>,
    ) {
        if self.is_session_locked() || !self.shell.workspace_enabled(workspace) {
            return;
        }
        let (mode, policy) = self.workspace_action_policy();
        if policy == sweets_config::WorkspaceShownElsewhere::Swap
            && mode == sweets_config::WorkspaceMode::PerMonitor
        {
            debug!("workspace swap policy refused: workspace_mode is per_monitor");
            return;
        }
        self.run_workspace_action(|shell| shell.switch_workspace(workspace, policy, step));
    }

    pub(crate) fn swap_workspace_with_adjacent_output(&mut self, direction: Direction) {
        self.run_workspace_action(|shell| shell.swap_workspace_with_adjacent_output(direction));
    }

    pub(crate) fn swap_workspace_with_cycled_output(&mut self, direction: CycleDirection) {
        self.run_workspace_action(|shell| shell.swap_workspace_with_cycled_output(direction));
    }

    fn run_workspace_action(
        &mut self,
        action: impl FnOnce(&mut crate::shell::ShellState) -> crate::shell::WorkspaceActionOutcome,
    ) {
        if self.is_session_locked() {
            return;
        }
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let outcome = action(&mut self.shell);
        self.apply_keyboard_focus(outcome.focus);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        if outcome.switched {
            self.follow_workspace();
        }
        self.redraw_requested = true;
    }

    pub(crate) fn move_focused_to_workspace(
        &mut self,
        workspace: WorkspaceId,
        follow: Option<bool>,
    ) {
        self.move_focused_to_workspace_with_step(workspace, follow, None);
    }

    fn move_focused_to_workspace_with_step(
        &mut self,
        workspace: WorkspaceId,
        follow: Option<bool>,
        step: Option<CycleDirection>,
    ) {
        if self.shell.workspace_enabled(workspace) {
            self.run_workspace_action(|shell| {
                shell.move_focused_to_workspace(workspace, follow, step)
            });
        }
    }

    pub(crate) fn move_focused_column_to_workspace(
        &mut self,
        workspace: WorkspaceId,
        follow: Option<bool>,
    ) {
        if self.window_grab_active() {
            debug!("workspace column move refused an active window grab");
            return;
        }
        if self.shell.workspace_enabled(workspace)
            && self.shell.can_move_focused_column_to_workspace(workspace)
        {
            self.run_workspace_action(|shell| {
                shell.move_focused_column_to_workspace(workspace, follow)
            });
        }
    }

    pub(crate) fn move_focused_column_to_output(
        &mut self,
        target: &sweets_config::ColumnOutputTarget,
    ) {
        if self.is_session_locked() || self.window_grab_active() {
            debug!("column output move refused while input is owned");
            return;
        }
        let Some((output, plan)) = self.shell.plan_column_output_move(target) else {
            debug!(
                ?target,
                "column output move refused: no column or usable destination"
            );
            return;
        };
        if !self.output_is_powered(output) {
            debug!(output, "column output move refused: monitor is powered off");
            return;
        }
        self.run_workspace_action(|shell| shell.move_focused_column_to_output(plan));
    }

    pub(crate) fn move_view_to_workspace(
        &mut self,
        id: ViewId,
        workspace: WorkspaceId,
        output: Option<&str>,
    ) -> Result<bool, crate::desktop::WorkspaceMoveError> {
        if self.is_session_locked() {
            return Ok(false);
        }
        let Some(target) = self
            .shell
            .resolve_toplevel_workspace_move(id, workspace, output)?
        else {
            return Ok(false);
        };
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let (changed, focus) = self.shell.move_toplevel_to_workspace(id, target);
        self.apply_keyboard_focus(focus);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested |= changed;
        Ok(changed)
    }

    pub(crate) fn toggle_special_workspace(&mut self, name: &sweets_config::SpecialName) -> bool {
        if self.is_session_locked() {
            return false;
        }
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let outcome = self.shell.toggle_special_workspace(name);
        self.apply_keyboard_focus(outcome.focus);
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested |= outcome.switched;
        outcome.switched
    }

    pub(crate) fn special_workspace_named_visible(
        &self,
        name: &sweets_config::SpecialName,
    ) -> bool {
        self.shell.special_workspace_named_visible(name)
    }

    pub(crate) fn select_special_workspace(
        &mut self,
        name: &sweets_config::SpecialName,
        action: sweets_config::SpecialViewAction,
    ) -> bool {
        if self.is_session_locked() {
            tracing::debug!(%name, ?action, "special selection refused while locked");
            return false;
        }
        let Some(selection) = self.shell.plan_special_workspace_selection(name, action) else {
            return false;
        };
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let outcome = self.shell.select_special_workspace(selection);
        if outcome.switched {
            tracing::info!(%name, ?action, "selected special workspace view");
        }
        self.apply_keyboard_focus(outcome.focus);
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested |= outcome.switched;
        outcome.switched
    }

    pub(crate) fn special_workspace_is_empty(&self, name: &sweets_config::SpecialName) -> bool {
        self.shell.special_workspace_is_empty(name)
    }

    pub(crate) fn move_focused_to_special_workspace(&mut self, name: &sweets_config::SpecialName) {
        if self.is_session_locked() {
            return;
        }
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let outcome = self.shell.move_focused_to_special_workspace(name);
        self.apply_keyboard_focus(outcome.focus);
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested |= outcome.switched;
    }

    pub(crate) fn replace_workspace_back_and_forth(&mut self, enabled: bool) {
        self.shell.replace_workspace_back_and_forth(enabled);
    }

    pub(crate) fn replace_workspace_wrap(&mut self, enabled: bool) {
        self.shell.replace_workspace_wrap(enabled);
    }

    pub(crate) fn replace_workspace_skip_empty(&mut self, enabled: bool) {
        self.shell.replace_workspace_skip_empty(enabled);
    }

    pub(crate) fn replace_workspace_move_follow(&mut self, follow: bool) {
        self.shell.replace_workspace_move_follow(follow);
    }

    pub(crate) fn replace_focus_cross_monitor(&mut self, enabled: bool) {
        self.shell.replace_focus_cross_monitor(enabled);
    }

    pub(crate) fn replace_focus_direction_only_overlap(&mut self, enabled: bool) {
        self.shell.replace_focus_direction_only_overlap(enabled);
    }

    pub(crate) fn replace_move_cross_monitor(&mut self, enabled: bool) {
        self.shell.replace_move_cross_monitor(enabled);
    }

    pub(crate) fn replace_drag_toggle_floating(&mut self, enabled: bool) {
        self.shell.replace_drag_toggle_floating(enabled);
    }

    pub(crate) fn replace_drag_center_cursor(&mut self, enabled: bool) {
        self.shell.replace_drag_center_cursor(enabled);
    }

    pub(crate) fn move_focused_to_output(
        &mut self,
        direction: Direction,
        workspace: OutputMoveWorkspace,
    ) {
        if self.is_session_locked() {
            return;
        }
        let destination = self.shell.output_move_destination(None, |desktop| {
            desktop.move_focused_to_output(direction, workspace)
        });
        if destination
            .as_deref()
            .is_none_or(|name| !self.output_is_powered(name))
        {
            debug!(?destination, "output move refused: no usable destination");
            return;
        }
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let change = self.shell.move_focused_to_output(direction, workspace);
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested = true;
    }

    pub(crate) fn move_focused_to_output_target(
        &mut self,
        selector: &sweets_config::MonitorSelector,
    ) {
        if self.is_session_locked() {
            return;
        }
        let Some(name) = self.shell.output_matching(selector) else {
            debug!(
                ?selector,
                "output move ignored: no matching enabled monitor"
            );
            return;
        };
        if !self.output_is_powered(name) {
            debug!(
                ?selector,
                output = name,
                "output move ignored: monitor is powered off"
            );
            return;
        }
        if self.selected_output_name() == Some(name) {
            debug!(
                ?selector,
                output = name,
                "output move ignored: monitor is already selected"
            );
            return;
        }
        let name = name.to_owned();
        debug!(?selector, output = name, "output move selector resolved");
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let change = self.shell.move_focused_to_output_named(&name);
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested = true;
    }

    /// moves the focused window to the next or previous monitor
    pub(crate) fn cycle_focused_to_output(
        &mut self,
        direction: CycleDirection,
        workspace: OutputMoveWorkspace,
    ) {
        if self.is_session_locked() {
            return;
        }
        let destination = self.shell.output_move_destination(None, |desktop| {
            desktop.cycle_focused_to_output(direction, workspace)
        });
        if destination
            .as_deref()
            .is_none_or(|name| !self.output_is_powered(name))
        {
            debug!(?destination, "output move refused: no usable destination");
            return;
        }
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let change = self.shell.cycle_focused_to_output(direction, workspace);
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested = true;
    }

    pub(crate) fn move_view_to_output(&mut self, id: ViewId, direction: Direction) -> bool {
        if self.is_session_locked() {
            return false;
        }
        let destination = self.shell.output_move_destination(Some(id), |desktop| {
            desktop.move_view_to_output(id, direction)
        });
        if destination
            .as_deref()
            .is_none_or(|name| !self.output_is_powered(name))
        {
            debug!(?destination, "output move refused: no usable destination");
            return false;
        }
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let (changed, focus) = self.shell.move_toplevel_to_output(id, direction);
        self.apply_keyboard_focus(focus);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested |= changed;
        changed
    }

    pub(crate) fn move_view_to_output_id(&mut self, id: ViewId, output_name: &str) -> Option<bool> {
        if self.is_session_locked() {
            return Some(false);
        }
        match self.shell.toplevel_output_move_required(id, output_name) {
            None => return None,
            Some(false) => return Some(false),
            Some(true) => {}
        }
        if !self.output_is_powered(output_name) {
            debug!(
                output = output_name,
                "output move refused: monitor is powered off"
            );
            return Some(false);
        }
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        let (changed, focus) = self.shell.move_toplevel_to_output_id(id, output_name);
        self.apply_keyboard_focus(focus);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested |= changed.unwrap_or(false);
        changed
    }
}
