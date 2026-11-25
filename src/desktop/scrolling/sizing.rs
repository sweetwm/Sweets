//! column widths and member heights on a strip

use sweets_config::ColumnWidth;
use tracing::debug;

use super::{ColumnId, ColumnWidthState, ResolvedStrip, ScrollCamera, actions::StripPosition};
use crate::desktop::{
    CycleDirection, DesktopState, ResizeAxis, ResizeDirection, ViewId, WorkspaceRef,
    resize::{DEFAULT_STACK_WEIGHT, keyboard_weight_pair},
};
use crate::layout::{self, StripWidth};

/// a sizing action on the focused scrolling column or slot
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ColumnSizing {
    Set(ColumnWidth),
    Cycle(CycleDirection),
    CycleMember(CycleDirection),
    ResetMember,
    ToggleFullWidth,
    Expand,
}

impl ColumnSizing {
    fn name(self) -> &'static str {
        match self {
            Self::Set(_) => "set_column_width",
            Self::Cycle(_) => "cycle_column_width",
            Self::CycleMember(_) => "cycle_member_size",
            Self::ResetMember => "reset_member_size",
            Self::ToggleFullWidth => "toggle_full_width",
            Self::Expand => "expand_column",
        }
    }
}

/// sizing a column change may have to be rolled back to
struct SavedColumn {
    views: Vec<(ViewId, ColumnWidthState, u32)>,
    camera: Option<ScrollCamera>,
}

impl DesktopState {
    pub(crate) fn size_column(&mut self, sizing: ColumnSizing) -> bool {
        let Some((current, position)) = self.focused_strip_position(sizing.name()) else {
            return false;
        };
        self.change_column(
            current,
            &position,
            sizing.name(),
            |desktop, resolved, column| {
                let strip = &resolved.strip;
                let Some(width) = strip.width(column) else {
                    return false;
                };
                let state = desktop.column_width_of(current);
                let next = match sizing {
                    ColumnSizing::Set(width) => {
                        let requested = ColumnWidthState::explicit(width);
                        if requested == state {
                            return false;
                        }
                        requested
                    }
                    ColumnSizing::CycleMember(_) | ColumnSizing::ResetMember => {
                        return desktop.change_member_size(current, &position, resolved, sizing);
                    }
                    ColumnSizing::Cycle(direction) => {
                        let presets = resolved.scrolling.column_widths();
                        let resolved = presets
                            .iter()
                            .map(|preset| {
                                strip
                                    .resolve(column, StripWidth::Configured(*preset))
                                    .unwrap_or(width)
                            })
                            .collect::<Vec<_>>();
                        let direction = match direction {
                            CycleDirection::Next => sweets_config::CycleDirection::Next,
                            CycleDirection::Previous => sweets_config::CycleDirection::Previous,
                        };
                        let Some(index) = layout::next_preset(width, &resolved, direction) else {
                            return false;
                        };
                        ColumnWidthState::explicit(presets[index])
                    }
                    ColumnSizing::ToggleFullWidth => ColumnWidthState {
                        full: !state.full,
                        ..state
                    },
                    ColumnSizing::Expand => {
                        let viewport = desktop.current_viewport(position.workspace, resolved);
                        let Some((expanded, first)) =
                            layout::expanded_width(strip, viewport, column)
                        else {
                            return false;
                        };
                        let explicit = state.explicit_width(expanded, resolved);
                        desktop.write_column_width(position.runs[column].column, explicit);
                        desktop.start_view_at(position.workspace, first);
                        return true;
                    }
                };
                desktop.write_column_width(position.runs[column].column, next);
                true
            },
        )
    }

    pub(in crate::desktop) fn resize_strip_column(
        &mut self,
        current: ViewId,
        axis: ResizeAxis,
        direction: ResizeDirection,
    ) -> bool {
        let Some(position) = self.strip_position(current) else {
            return false;
        };
        // axis is physical, on a vertical strip it is the height that
        // resizes a column
        let along =
            (axis == ResizeAxis::Horizontal) == self.strip_axes(position.workspace).horizontal();
        let action = if along {
            "resize column width"
        } else {
            "resize column member"
        };
        self.change_column(current, &position, action, |desktop, resolved, column| {
            if along {
                desktop.step_column_width(current, &position, resolved, column, direction)
            } else {
                desktop.trade_member_height(&position, direction)
            }
        })
    }

    /// restores every column of a strip to the configured width and even heights
    pub(in crate::desktop) fn reset_strip_sizing(&mut self, workspace: WorkspaceRef) -> bool {
        let mut changed = false;
        for view in self
            .views
            .iter_mut()
            .filter(|view| view.workspace == workspace)
        {
            changed |= view.column_width != ColumnWidthState::default()
                || view.column_weight != DEFAULT_STACK_WEIGHT;
            view.column_width = ColumnWidthState::default();
            view.column_weight = DEFAULT_STACK_WEIGHT;
        }
        changed
    }

    pub(crate) fn set_opening_column_width(&mut self, id: ViewId, width: ColumnWidth) {
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.column_width = ColumnWidthState::explicit(width);
        }
    }

    /// applies change to the column at position, keeping it only when some
    /// member's size actually changed
    fn change_column(
        &mut self,
        current: ViewId,
        position: &StripPosition,
        action: &str,
        change: impl FnOnce(&mut Self, &ResolvedStrip, usize) -> bool,
    ) -> bool {
        let workspace = position.workspace;
        let Some(bounds) = self
            .workspace(workspace)
            .and_then(|record| record.last_bounds)
        else {
            debug!(action, "column sizing ignored: the workspace has no bounds");
            return false;
        };
        let Some(resolved) = self.resolve_strip(workspace, bounds) else {
            return false;
        };
        let members = position.runs[position.column].members.clone();
        let saved = self.save_column(workspace, position.runs[position.column].column);
        let sizes = |desktop: &Self| {
            members
                .iter()
                .map(|id| desktop.target(*id).map(|target| target.size))
                .collect::<Vec<_>>()
        };
        let before = sizes(self);
        if !change(self, &resolved, position.column) {
            debug!(
                action,
                view = current.number(),
                "column sizing had nothing to change"
            );
            return false;
        }
        self.retile_workspace(workspace);
        if sizes(self) == before {
            self.restore_column(workspace, saved);
            self.retile_workspace(workspace);
            debug!(
                action,
                view = current.number(),
                "column sizing rolled back: no window changed size"
            );
            return false;
        }
        self.reveal_view(current);
        true
    }

    fn step_column_width(
        &mut self,
        current: ViewId,
        position: &StripPosition,
        resolved: &ResolvedStrip,
        column: usize,
        direction: ResizeDirection,
    ) -> bool {
        let strip = &resolved.strip;
        let (Some(width), Some(floor)) = (strip.width(column), strip.minimum_width(column)) else {
            return false;
        };
        let basis = i64::from(self.scrolling.resize_step());
        let step = i64::from(strip.span()) * basis / i64::from(ColumnWidth::PROPORTION_DENOMINATOR);
        let step = i32::try_from(step.max(1)).unwrap_or(1);
        let asked = match direction {
            ResizeDirection::Grow => width.saturating_add(step),
            ResizeDirection::Shrink => width.saturating_sub(step),
        }
        .max(floor);
        let fixed = ColumnWidth::Fixed(u16::try_from(asked).unwrap_or(ColumnWidth::FIXED_MAX));
        let Some(target) = strip.resolve(column, StripWidth::Configured(fixed)) else {
            return false;
        };
        if target == width {
            return false;
        }
        let explicit = self
            .column_width_of(current)
            .explicit_width(target, resolved);
        self.write_column_width(position.runs[column].column, explicit);
        true
    }

    fn trade_member_height(
        &mut self,
        position: &StripPosition,
        direction: ResizeDirection,
    ) -> bool {
        let members = &position.runs[position.column].members;
        let neighbor = members
            .get(position.member + 1)
            .or_else(|| {
                position
                    .member
                    .checked_sub(1)
                    .and_then(|index| members.get(index))
            })
            .copied();
        let (Some(own), Some(neighbor)) = (members.get(position.member).copied(), neighbor) else {
            return false;
        };
        let weight = |id: ViewId| {
            self.view(id)
                .map_or(DEFAULT_STACK_WEIGHT, |view| view.column_weight)
        };
        let Some((own_weight, neighbor_weight)) =
            keyboard_weight_pair(weight(own), weight(neighbor), direction)
        else {
            return false;
        };
        for view in &mut self.views {
            if view.id == own {
                view.column_weight = own_weight;
            } else if view.id == neighbor {
                view.column_weight = neighbor_weight;
            }
        }
        true
    }

    /// anchors the view at the leading edge of column
    fn start_view_at(&mut self, workspace: WorkspaceRef, column: usize) {
        let Some(bounds) = self
            .workspace(workspace)
            .and_then(|record| record.last_bounds)
        else {
            return;
        };
        let Some(resolved) = self.resolve_strip(workspace, bounds) else {
            return;
        };
        if let Some(start) = resolved.strip.start(column) {
            let viewport = resolved.strip.place(start);
            self.store_camera(workspace, bounds, &resolved, viewport, Some(column));
        }
    }

    fn column_width_of(&self, id: ViewId) -> ColumnWidthState {
        self.view(id)
            .map(|view| view.column_width)
            .unwrap_or_default()
    }

    fn save_column(&self, workspace: WorkspaceRef, column: ColumnId) -> SavedColumn {
        SavedColumn {
            views: self
                .views
                .iter()
                .filter(|view| view.column == Some(column))
                .map(|view| (view.id, view.column_width, view.column_weight))
                .collect(),
            camera: self
                .workspace(workspace)
                .and_then(|record| record.scroll_camera),
        }
    }

    fn restore_column(&mut self, workspace: WorkspaceRef, saved: SavedColumn) {
        for (id, width, weight) in saved.views {
            if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
                view.column_width = width;
                view.column_weight = weight;
            }
        }
        if let Some(record) = self.workspace_mut(workspace) {
            record.scroll_camera = saved.camera;
        }
    }
}

impl ColumnWidthState {
    /// Resolve pixels in the unit the column already uses.
    pub(super) fn explicit_width(self, pixels: i32, resolved: &ResolvedStrip) -> Self {
        let proportional = self.full
            || matches!(
                self.width.unwrap_or(resolved.scrolling.column_width()),
                ColumnWidth::Proportion(_)
            );
        Self::explicit(if proportional {
            layout::proportion_for(pixels, resolved.strip.span(), resolved.strip.inner())
        } else {
            ColumnWidth::Fixed(u16::try_from(pixels.max(1)).unwrap_or(ColumnWidth::FIXED_MAX))
        })
    }
}
