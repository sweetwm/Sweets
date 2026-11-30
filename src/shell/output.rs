//! output movement resolves its destination before changing input or presentation
use super::{
    KeyboardFocusChange, ShellState, WorkspaceActionOutcome, relayout::LayoutRepositionPolicy,
};
use crate::desktop::{ColumnOutputMove, CycleDirection, Direction, OutputMoveWorkspace, ViewId};

impl ShellState {
    pub(crate) fn plan_column_output_move(
        &self,
        target: &sweets_config::ColumnOutputTarget,
    ) -> Option<(&str, ColumnOutputMove)> {
        self.desktop.plan_column_output_move(target)
    }

    pub(crate) fn move_focused_column_to_output(
        &mut self,
        plan: ColumnOutputMove,
    ) -> WorkspaceActionOutcome {
        let source = self.desktop.selected_output_name().map(str::to_owned);
        if let Some(source_output) = source
            && self.desktop.column_output_move_is_current(&plan)
        {
            self.capture_resize_presentation();
            if self.desktop.move_focused_column_to_output(&plan) {
                self.pending_layout_reposition = LayoutRepositionPolicy::KeyboardOutputMove {
                    members: plan.members,
                    source_output,
                };
                self.stage_resize_transaction();
                return WorkspaceActionOutcome {
                    focus: self.deliver_keyboard_focus(),
                    switched: true,
                };
            }
            self.finish_resize_transactions();
        }
        tracing::debug!("column output move refused: source or destination changed");
        WorkspaceActionOutcome {
            focus: None,
            switched: false,
        }
    }

    /// resolve movement on a policy copy before cancelling grabs or changing focus
    pub(crate) fn output_move_destination(
        &self,
        view: Option<crate::desktop::ViewId>,
        movement: impl FnOnce(&mut crate::desktop::DesktopState) -> bool,
    ) -> Option<String> {
        let mut preview = self.desktop.clone();
        let view = view.or_else(|| preview.focused())?;
        if !movement(&mut preview) {
            return None;
        }
        preview.output_name_for_view(view).map(str::to_owned)
    }

    pub(crate) fn move_focused_to_output(
        &mut self,
        direction: Direction,
        workspace: OutputMoveWorkspace,
    ) -> Option<KeyboardFocusChange> {
        let moved = self.desktop.focused();
        let source_output = moved
            .and_then(|id| self.desktop.output_name_for_view(id))
            .map(str::to_owned);
        let special_visible = self.desktop.special_workspace_visible();
        self.capture_resize_presentation();
        if !self.desktop.move_focused_to_output(direction, workspace) {
            self.finish_resize_transactions();
            return self.deliver_keyboard_focus();
        }
        self.finish_special_workspace_change(special_visible);
        self.qualify_keyboard_output_move(moved, source_output);
        self.stage_resize_transaction();
        self.deliver_keyboard_focus()
    }

    pub(crate) fn move_focused_to_output_named(
        &mut self,
        name: &str,
    ) -> Option<KeyboardFocusChange> {
        let moved = self.desktop.focused();
        let source_output = moved
            .and_then(|id| self.desktop.output_name_for_view(id))
            .map(str::to_owned);
        let special_visible = self.desktop.special_workspace_visible();
        self.capture_resize_presentation();
        if !self.desktop.move_focused_to_output_named(name) {
            self.finish_resize_transactions();
            return self.deliver_keyboard_focus();
        }
        self.finish_special_workspace_change(special_visible);
        self.qualify_keyboard_output_move(moved, source_output);
        self.stage_resize_transaction();
        self.deliver_keyboard_focus()
    }

    pub(crate) fn cycle_focused_to_output(
        &mut self,
        direction: CycleDirection,
        workspace: OutputMoveWorkspace,
    ) -> Option<KeyboardFocusChange> {
        let moved = self.desktop.focused();
        let source_output = moved
            .and_then(|id| self.desktop.output_name_for_view(id))
            .map(str::to_owned);
        let special_visible = self.desktop.special_workspace_visible();
        self.capture_resize_presentation();
        if !self.desktop.cycle_focused_to_output(direction, workspace) {
            self.finish_resize_transactions();
            return self.deliver_keyboard_focus();
        }
        self.finish_special_workspace_change(special_visible);
        self.qualify_keyboard_output_move(moved, source_output);
        self.stage_resize_transaction();
        self.deliver_keyboard_focus()
    }

    pub(crate) fn move_toplevel_to_output(
        &mut self,
        id: ViewId,
        direction: Direction,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let source_output = self.desktop.output_name_for_view(id).map(str::to_owned);
        let special_visible = self.desktop.special_workspace_visible();
        self.capture_resize_presentation();
        if !self.desktop.move_view_to_output(id, direction) {
            self.finish_resize_transactions();
            return (false, self.deliver_keyboard_focus());
        }
        self.finish_special_workspace_change(special_visible);
        self.qualify_keyboard_output_move(Some(id), source_output);
        self.stage_resize_transaction();
        (true, self.deliver_keyboard_focus())
    }

    pub(crate) fn move_toplevel_to_output_id(
        &mut self,
        id: ViewId,
        output_name: &str,
    ) -> (Option<bool>, Option<KeyboardFocusChange>) {
        let source_output = self.desktop.output_name_for_view(id).map(str::to_owned);
        let special_visible = self.desktop.special_workspace_visible();
        self.capture_resize_presentation();
        let changed = self.desktop.move_view_to_output_name(id, output_name);
        if changed == Some(true) {
            self.finish_special_workspace_change(special_visible);
            self.qualify_keyboard_output_move(Some(id), source_output);
            self.stage_resize_transaction();
        } else {
            self.finish_resize_transactions();
        }
        (changed, self.deliver_keyboard_focus())
    }
}
