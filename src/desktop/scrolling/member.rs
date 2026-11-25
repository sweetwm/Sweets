//! focused slot sizing without retaining a second size policy

use super::{ResolvedStrip, actions::StripPosition, sizing::ColumnSizing};
use crate::{
    desktop::{DesktopState, ViewId, resize::DEFAULT_STACK_WEIGHT},
    layout,
};

impl DesktopState {
    pub(super) fn change_member_size(
        &mut self,
        current: ViewId,
        position: &StripPosition,
        resolved: &ResolvedStrip,
        sizing: ColumnSizing,
    ) -> bool {
        if position.runs[position.column].members.len() < 2 {
            return false;
        }
        let weight = match sizing {
            ColumnSizing::ResetMember => DEFAULT_STACK_WEIGHT,
            ColumnSizing::CycleMember(direction) => {
                let Some(target) = self.target(current) else {
                    return false;
                };
                let size = resolved.strip.axes().across_size(target.size);
                let presets = self.scrolling.member_sizes();
                let choices = presets
                    .iter()
                    .map(|preset| {
                        resolved
                            .strip
                            .member_preset(position.column, position.member, *preset)
                    })
                    .collect::<Option<Vec<_>>>();
                let Some(choices) = choices else {
                    return false;
                };
                let sizes = choices.iter().map(|(_, size)| *size).collect::<Vec<_>>();
                let direction = match direction {
                    crate::desktop::CycleDirection::Next => sweets_config::CycleDirection::Next,
                    crate::desktop::CycleDirection::Previous => {
                        sweets_config::CycleDirection::Previous
                    }
                };
                let Some(index) = layout::next_preset(size, &sizes, direction) else {
                    return false;
                };
                choices[index].0
            }
            ColumnSizing::Set(_)
            | ColumnSizing::Cycle(_)
            | ColumnSizing::ToggleFullWidth
            | ColumnSizing::Expand => return false,
        };
        let Some(view) = self.views.iter_mut().find(|view| view.id == current) else {
            return false;
        };
        if view.column_weight == weight {
            return false;
        }
        view.column_weight = weight;
        true
    }
}
