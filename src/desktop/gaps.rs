use tracing::debug;

use super::{DesktopState, ResizeDirection, RuntimeGaps};

impl DesktopState {
    pub(crate) fn replace_gaps_step(&mut self, step: u16) -> bool {
        if self.gaps_step == step {
            return false;
        }
        self.gaps_step = step;
        true
    }

    pub(crate) fn change_gaps(
        &mut self,
        target: sweets_config::GapsTarget,
        direction: ResizeDirection,
    ) -> bool {
        let Some(workspace_id) = self.selected_workspace_id() else {
            return false;
        };
        let Some(current) = self
            .workspace(workspace_id)
            .map(|workspace| self.gaps_for(workspace))
        else {
            return false;
        };
        let step = i32::from(self.gaps_step);
        let amount = match direction {
            ResizeDirection::Grow => step,
            ResizeDirection::Shrink => -step,
        };
        let next = current.adjusted(target, amount);
        if next == current {
            debug!(?target, ?direction, "gap adjustment reached its bound");
            return false;
        }
        let Some(workspace) = self.workspace_mut(workspace_id) else {
            return false;
        };
        workspace.runtime_gaps = Some(RuntimeGaps::Visible(next));
        self.retile_workspace(workspace_id);
        let resolved = self.gaps_for_workspace(workspace_id);
        debug!(?target, ?direction, ?resolved, "workspace gaps changed");
        true
    }

    pub(crate) fn toggle_gaps(&mut self) -> bool {
        let Some(workspace_id) = self.selected_workspace_id() else {
            return false;
        };
        let Some(runtime) = self
            .workspace(workspace_id)
            .map(|workspace| workspace.runtime_gaps)
        else {
            return false;
        };
        let next = match runtime {
            None => Some(RuntimeGaps::Hidden(None)),
            Some(RuntimeGaps::Visible(gaps)) => Some(RuntimeGaps::Hidden(Some(gaps))),
            Some(RuntimeGaps::Hidden(restore)) => restore.map(RuntimeGaps::Visible),
        };
        let Some(workspace) = self.workspace_mut(workspace_id) else {
            return false;
        };
        workspace.runtime_gaps = next;
        self.retile_workspace(workspace_id);
        let resolved = self.gaps_for_workspace(workspace_id);
        debug!(?resolved, "workspace gaps toggled");
        true
    }

    pub(crate) fn clear_gaps_overrides(&mut self) -> bool {
        let workspaces = self
            .workspaces
            .iter_mut()
            .chain(
                self.specials
                    .iter_mut()
                    .map(|special| &mut special.workspace),
            )
            .filter_map(|workspace| workspace.runtime_gaps.take().map(|_| workspace.id))
            .collect::<Vec<_>>();
        for workspace in &workspaces {
            self.retile_workspace(*workspace);
        }
        !workspaces.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::DesktopState;
    use crate::{
        desktop::{LayoutResetScope, OutputDescriptor, ResizeDirection},
        layout::{LayoutEdges, LayoutGaps, LayoutKind, LayoutRect, LayoutStyleOverrides},
    };
    use sweets_config::GapsTarget;

    fn desktop() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1_000, 800)),
        )]);
        assert!(desktop.update_layout_config(
            None,
            None,
            None,
            Some(LayoutGaps::new(8, LayoutEdges::new(4, 8, 12, 16), true,)),
            None,
            None,
        ));
        desktop
    }

    #[test]
    fn runtime_gap_steps_start_from_the_resolved_value_and_preserve_other_fields() {
        let mut desktop = desktop();
        desktop.replace_layout_styles(LayoutStyleOverrides::default().with_gaps(
            LayoutKind::Tile,
            Some(20),
            None,
            None,
        ));
        let workspace = desktop
            .selected_workspace_id()
            .unwrap_or_else(|| panic!("the output has a selected workspace"));

        assert!(desktop.change_gaps(GapsTarget::Inner, ResizeDirection::Grow));
        assert_eq!(
            desktop.gaps_for_workspace(workspace),
            LayoutGaps::new(25, LayoutEdges::new(4, 8, 12, 16), true)
        );
        assert!(desktop.change_gaps(GapsTarget::Outer, ResizeDirection::Shrink));
        assert_eq!(
            desktop.gaps_for_workspace(workspace),
            LayoutGaps::new(25, LayoutEdges::new(0, 3, 7, 11), true)
        );
    }

    #[test]
    fn toggle_restores_an_adjustment_and_reload_clear_restores_configuration() {
        let mut desktop = desktop();
        let workspace = desktop
            .selected_workspace_id()
            .unwrap_or_else(|| panic!("the output has a selected workspace"));
        let configured = desktop.gaps_for_workspace(workspace);

        assert!(desktop.change_gaps(GapsTarget::Inner, ResizeDirection::Grow));
        let adjusted = desktop.gaps_for_workspace(workspace);
        assert!(desktop.toggle_gaps());
        assert_eq!(desktop.gaps_for_workspace(workspace), LayoutGaps::default());
        assert!(desktop.toggle_gaps());
        assert_eq!(desktop.gaps_for_workspace(workspace), adjusted);
        assert!(desktop.clear_gaps_overrides());
        assert_eq!(desktop.gaps_for_workspace(workspace), configured);
        assert!(!desktop.clear_gaps_overrides());
    }

    #[test]
    fn layout_reset_clears_gaps_even_for_monocle() {
        let mut desktop = desktop();
        let workspace = desktop
            .selected_workspace_id()
            .unwrap_or_else(|| panic!("the output has a selected workspace"));
        let configured = desktop.gaps_for_workspace(workspace);
        assert!(desktop.set_layout(sweets_config::LayoutKind::Monocle));
        assert!(desktop.change_gaps(GapsTarget::Outer, ResizeDirection::Grow));
        assert!(desktop.reset_layout(LayoutResetScope::Current));
        assert_eq!(desktop.gaps_for_workspace(workspace), configured);
    }

    #[test]
    fn gap_steps_stop_at_the_configuration_bounds() {
        let mut desktop = desktop();
        let workspace = desktop
            .selected_workspace_id()
            .unwrap_or_else(|| panic!("the output has a selected workspace"));
        assert!(desktop.replace_gaps_step(sweets_config::GapsConfig::MAX));

        assert!(desktop.change_gaps(GapsTarget::Inner, ResizeDirection::Grow));
        assert_eq!(desktop.gaps_for_workspace(workspace).inner(), 4_096);
        assert!(!desktop.change_gaps(GapsTarget::Inner, ResizeDirection::Grow));
        assert!(desktop.change_gaps(GapsTarget::Inner, ResizeDirection::Shrink));
        assert_eq!(desktop.gaps_for_workspace(workspace).inner(), 0);
        assert!(!desktop.change_gaps(GapsTarget::Inner, ResizeDirection::Shrink));
    }
}
