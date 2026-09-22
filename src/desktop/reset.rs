use super::{DesktopState, WorkspaceRef};
use crate::layout::LayoutKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LayoutResetScope {
    Current,
    All,
}

#[derive(Clone, Copy)]
enum ResetWeight {
    Stack,
    Grid,
}

#[derive(Clone, Copy, Default)]
struct ResetPolicy {
    master_ratio: bool,
    master_count: bool,
    master_position: bool,
    weight: Option<ResetWeight>,
    grid_rows: bool,
    dwindle_splits: bool,
    strip_sizing: bool,
    strip_direction: bool,
}

impl DesktopState {
    pub(crate) fn reset_layout(&mut self, scope: LayoutResetScope) -> bool {
        let workspaces: Vec<WorkspaceRef> = match scope {
            LayoutResetScope::Current => self.selected_workspace_id().into_iter().collect(),
            LayoutResetScope::All => self
                .workspaces
                .iter()
                .filter(|workspace| {
                    workspace.id.is_special()
                        || workspace
                            .id
                            .numbered()
                            .is_some_and(|id| id.number() <= self.workspace_count)
                })
                .map(|workspace| workspace.id)
                .chain(self.special_refs())
                .collect(),
        };
        let mut changed = false;
        for workspace in workspaces {
            changed |= self.reset_workspace_layout(workspace);
        }
        changed
    }

    fn reset_workspace_layout(&mut self, workspace_id: WorkspaceRef) -> bool {
        let Some(layout) = self
            .workspace(workspace_id)
            .map(|workspace| workspace.layout)
        else {
            return false;
        };
        let policy = reset_policy(layout).unwrap_or_default();
        let default_ratio = self.default_master_ratio;
        let default_count = self.default_master_count;
        let default_position = self.default_master_position;
        let default_direction = self.scrolling.direction();
        let mut changed = false;
        {
            let Some(workspace) = self.workspace_mut(workspace_id) else {
                return false;
            };
            changed |= workspace.runtime_gaps.take().is_some();
            if policy.master_ratio {
                changed |=
                    workspace.master_ratio != default_ratio || workspace.master_ratio_overridden;
                workspace.master_ratio = default_ratio;
                workspace.master_ratio_overridden = false;
            }
            if policy.master_count {
                changed |=
                    workspace.master_count != default_count || workspace.master_count_overridden;
                workspace.master_count = default_count;
                workspace.master_count_overridden = false;
            }
            if policy.master_position {
                changed |= workspace.master_position != default_position
                    || workspace.master_position_overridden;
                workspace.master_position = default_position;
                workspace.master_position_overridden = false;
            }
            if policy.strip_direction {
                changed |= workspace.strip_direction != default_direction
                    || workspace.strip_direction_overridden;
                workspace.strip_direction = default_direction;
                workspace.strip_direction_overridden = false;
            }
            if policy.grid_rows {
                changed |= !workspace.grid_row_weights.is_empty();
                workspace.grid_row_weights.clear();
            }
            if policy.dwindle_splits {
                changed |= !workspace.dwindle_ratios.is_empty();
                workspace.dwindle_ratios.clear();
            }
        }

        if let Some(weight) = policy.weight {
            for view in self
                .views
                .iter_mut()
                .filter(|view| view.workspace == workspace_id)
            {
                let value = match weight {
                    ResetWeight::Stack => &mut view.stack_weight,
                    ResetWeight::Grid => &mut view.grid_weight,
                };
                changed |= *value != super::resize::DEFAULT_STACK_WEIGHT;
                *value = super::resize::DEFAULT_STACK_WEIGHT;
            }
        }
        if policy.strip_sizing {
            changed |= self.reset_strip_sizing(workspace_id);
        }
        if changed {
            self.retile_workspace(workspace_id);
            if policy.strip_sizing
                && let Some(focused) = self
                    .workspace(workspace_id)
                    .and_then(|workspace| workspace.focused)
            {
                self.reveal_view(focused);
            }
        }
        changed
    }
}

fn reset_policy(layout: LayoutKind) -> Option<ResetPolicy> {
    let policy = match layout {
        LayoutKind::Tile | LayoutKind::Centered => ResetPolicy {
            master_ratio: true,
            master_count: true,
            master_position: true,
            weight: Some(ResetWeight::Stack),
            ..Default::default()
        },
        LayoutKind::Grid => ResetPolicy {
            weight: Some(ResetWeight::Grid),
            grid_rows: true,
            ..Default::default()
        },
        LayoutKind::Columns => ResetPolicy {
            master_position: true,
            weight: Some(ResetWeight::Stack),
            ..Default::default()
        },
        LayoutKind::Deck => ResetPolicy {
            master_ratio: true,
            master_count: true,
            master_position: true,
            ..Default::default()
        },
        LayoutKind::Dwindle => ResetPolicy {
            master_ratio: true,
            master_position: true,
            dwindle_splits: true,
            ..Default::default()
        },
        LayoutKind::Scrolling => ResetPolicy {
            strip_sizing: true,
            strip_direction: true,
            ..Default::default()
        },
        LayoutKind::Monocle => return None,
    };
    Some(policy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desktop::OutputDescriptor,
        layout::{LayoutBorder, LayoutGaps, LayoutRect, MasterPosition, MasterRatio},
    };

    fn desktop(layout: LayoutKind, mode: sweets_config::WorkspaceMode) -> DesktopState {
        DesktopState::new(
            layout,
            MasterRatio::new(60),
            MasterPosition::Right,
            LayoutGaps::default(),
            LayoutBorder::default(),
            mode,
        )
    }

    #[test]
    fn current_reset_restores_only_the_active_layout_state() {
        for layout in LayoutKind::ALL {
            let mut desktop = desktop(layout, sweets_config::WorkspaceMode::Shared);
            desktop.sync_outputs(vec![OutputDescriptor::test(
                "test",
                LayoutRect::new((0, 0), (1200, 800)),
            )]);
            let mut tiled = Vec::new();
            for _ in 0..3 {
                let Some(view) = desktop.create_view(false) else {
                    panic!("test view IDs must remain available");
                };
                assert!(desktop.map_view(view));
                tiled.push(view);
            }
            let Some(floating) = desktop.create_view(true) else {
                panic!("test floating view ID must remain available");
            };
            assert!(desktop.map_view(floating));
            let Some(minimized) = tiled.first().copied() else {
                panic!("test tiled view must exist");
            };
            assert!(desktop.set_minimized(minimized, true));
            let Some(workspace_id) = desktop.selected_workspace_id() else {
                panic!("test output must select a workspace");
            };
            let Some(workspace) = desktop.workspace_mut(workspace_id) else {
                panic!("selected test workspace must exist");
            };
            workspace.layout_overridden = true;
            workspace.master_ratio = MasterRatio::new(35);
            workspace.master_ratio_overridden = true;
            workspace.master_position = MasterPosition::Top;
            workspace.master_position_overridden = true;
            workspace.dwindle_ratios = vec![MasterRatio::new(40), MasterRatio::new(70)];
            workspace.grid_row_weights = vec![700, 1_300];
            workspace.strip_direction = sweets_config::StripDirection::Down;
            workspace.strip_direction_overridden = true;
            for (index, view) in desktop
                .views
                .iter_mut()
                .filter(|view| view.workspace == workspace_id)
                .enumerate()
            {
                view.stack_weight = 600 + u32::try_from(index).unwrap_or_default() * 100;
                view.grid_weight = 1_200 + u32::try_from(index).unwrap_or_default() * 100;
                view.column_weight = 700;
                view.column_width = super::super::scrolling::ColumnWidthState::explicit(
                    sweets_config::ColumnWidth::Fixed(300),
                );
            }
            desktop.retile_workspace(workspace_id);
            let order = desktop
                .workspace(workspace_id)
                .map(|workspace| workspace.tiled_order.clone())
                .unwrap_or_default();
            let focus = desktop.focused();

            let ratio_reset = matches!(
                layout,
                LayoutKind::Tile | LayoutKind::Centered | LayoutKind::Deck | LayoutKind::Dwindle
            );
            let position_reset = !matches!(
                layout,
                LayoutKind::Monocle | LayoutKind::Grid | LayoutKind::Scrolling
            );
            let stack_reset = matches!(
                layout,
                LayoutKind::Tile | LayoutKind::Centered | LayoutKind::Columns
            );
            let grid_reset = layout == LayoutKind::Grid;
            let strip_reset = layout == LayoutKind::Scrolling;
            assert_eq!(
                desktop.reset_layout(LayoutResetScope::Current),
                layout != LayoutKind::Monocle,
                "unexpected reset result for {layout:?}"
            );

            let Some(workspace) = desktop.workspace(workspace_id) else {
                panic!("reset workspace must remain present");
            };
            assert_eq!(workspace.layout, layout);
            assert!(workspace.layout_overridden);
            assert_eq!(workspace.tiled_order, order);
            assert_eq!(desktop.focused(), focus);
            assert_eq!(
                workspace.master_ratio,
                if ratio_reset {
                    MasterRatio::new(60)
                } else {
                    MasterRatio::new(35)
                }
            );
            assert_eq!(workspace.master_ratio_overridden, !ratio_reset);
            assert_eq!(
                workspace.master_position,
                if position_reset {
                    MasterPosition::Right
                } else {
                    MasterPosition::Top
                }
            );
            assert_eq!(workspace.master_position_overridden, !position_reset);
            assert_eq!(workspace.grid_row_weights.is_empty(), grid_reset);
            assert_eq!(
                workspace.strip_direction,
                if strip_reset {
                    sweets_config::StripDirection::Right
                } else {
                    sweets_config::StripDirection::Down
                }
            );
            assert_eq!(workspace.strip_direction_overridden, !strip_reset);
            assert_eq!(
                workspace.dwindle_ratios.is_empty(),
                layout == LayoutKind::Dwindle
            );
            for view in desktop
                .views
                .iter()
                .filter(|view| view.workspace == workspace_id)
            {
                assert_eq!(
                    view.stack_weight == super::super::resize::DEFAULT_STACK_WEIGHT,
                    stack_reset
                );
                assert_eq!(
                    view.grid_weight == super::super::resize::DEFAULT_STACK_WEIGHT,
                    grid_reset
                );
                assert_eq!(
                    view.column_width == super::super::scrolling::ColumnWidthState::default()
                        && view.column_weight == super::super::resize::DEFAULT_STACK_WEIGHT,
                    strip_reset,
                    "strip sizing after resetting {layout:?}"
                );
            }
        }
    }

    #[test]
    fn all_reset_covers_distinct_enabled_per_monitor_workspaces() {
        let mut desktop = desktop(LayoutKind::Tile, sweets_config::WorkspaceMode::PerMonitor);
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (1000, 800))),
            OutputDescriptor::test("right", LayoutRect::new((1000, 0), (1000, 800))),
        ]);
        desktop.workspace_count = 1;
        let enabled = desktop
            .workspaces
            .iter()
            .filter(|workspace| workspace.id.numbered().is_some_and(|id| id.number() == 1))
            .map(|workspace| workspace.id)
            .collect::<Vec<_>>();
        assert_eq!(enabled.len(), 2);
        for workspace in desktop
            .workspaces
            .iter_mut()
            .filter(|workspace| enabled.contains(&workspace.id))
        {
            workspace.master_ratio = MasterRatio::new(30);
            workspace.master_ratio_overridden = true;
        }
        let disabled = desktop
            .workspaces
            .iter_mut()
            .find(|workspace| workspace.id.numbered().is_some_and(|id| id.number() == 2));
        let Some(disabled) = disabled else {
            panic!("disabled per-monitor workspace must exist");
        };
        let disabled_id = disabled.id;
        disabled.master_ratio = MasterRatio::new(40);
        disabled.master_ratio_overridden = true;

        assert!(desktop.reset_layout(LayoutResetScope::All));
        for workspace in enabled {
            let Some(workspace) = desktop.workspace(workspace) else {
                panic!("enabled workspace must remain present");
            };
            assert_eq!(workspace.master_ratio, MasterRatio::new(60));
            assert!(!workspace.master_ratio_overridden);
        }
        let Some(disabled) = desktop.workspace(disabled_id) else {
            panic!("disabled workspace must remain present");
        };
        assert_eq!(disabled.master_ratio, MasterRatio::new(40));
        assert!(disabled.master_ratio_overridden);
    }
}
