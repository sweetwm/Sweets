use super::{DesktopState, ViewId, ViewLifecycle, ViewMode, WorkspaceId, WorkspaceRef, floating};

/// what a spawn origin did to a window that has not mapped yet
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OriginPlacement {
    /// the window now opens on the origin workspace
    Moved,
    /// it was already going to open there
    AlreadyThere,
    /// the origin workspace, or the output it belonged to, is gone
    Stale,
}

impl DesktopState {
    /// the workspace a window created right now would open on
    pub(crate) fn spawn_origin_workspace(&self) -> WorkspaceRef {
        self.active_workspace_id()
    }

    pub(crate) fn launch_workspace(&self, number: u8) -> Option<WorkspaceId> {
        let workspace = WorkspaceId::from_number(number)?;
        let workspace = match self.workspace_mode {
            sweets_config::WorkspaceMode::Shared => workspace,
            sweets_config::WorkspaceMode::PerMonitor => {
                WorkspaceId::for_output(number, self.selected_output?)
            }
        };
        let workspace = self.resolve_workspace_request(workspace, None)?;
        self.origin_is_live(workspace.into()).then_some(workspace)
    }

    pub(crate) fn place_unmapped_on_launch_workspace(
        &mut self,
        view: ViewId,
        workspace: WorkspaceId,
    ) -> Option<OriginPlacement> {
        let current = self.view(view)?;
        if current.lifecycle != ViewLifecycle::Unmapped || current.workspace.is_scratchpad() {
            return None;
        }
        if !self.origin_is_live(workspace.into()) {
            return Some(OriginPlacement::Stale);
        }
        Some(if self.set_unmapped_workspace(view, workspace.into()) {
            OriginPlacement::Moved
        } else {
            OriginPlacement::AlreadyThere
        })
    }

    /// moves a pending view onto the workspace its launch recorded
    pub(crate) fn place_unmapped_at_origin(
        &mut self,
        id: ViewId,
        origin: WorkspaceRef,
    ) -> Option<OriginPlacement> {
        let view = self.view(id)?;
        if view.lifecycle != ViewLifecycle::Unmapped {
            return None;
        }
        let current = view.workspace;
        if current.is_scratchpad() || current == origin {
            return Some(OriginPlacement::AlreadyThere);
        }
        if !self.origin_is_live(origin) {
            return Some(OriginPlacement::Stale);
        }
        let from = self.bounds_for_workspace(current);
        let to = self.bounds_for_workspace(origin);
        let view = self
            .views
            .iter_mut()
            .find(|view| view.id == id && view.lifecycle == ViewLifecycle::Unmapped)?;
        view.workspace = origin;
        if view.mode == ViewMode::Floating {
            // preserve ordinary opening geometry's offset. pointer rule is
            // recalculated by the shell after this move against the new output
            view.floating_geometry = match (view.floating_geometry, from, to) {
                (Some(geometry), Some(from), Some(to)) => {
                    Some(floating::translate_recoverable(geometry, from, to))
                }
                _ => None,
            };
        }
        Some(OriginPlacement::Moved)
    }

    fn origin_is_live(&self, origin: WorkspaceRef) -> bool {
        if self.workspace(origin).is_none() {
            return false;
        }
        let Some(numbered) = origin.numbered() else {
            return true;
        };
        self.workspace_reachable(numbered)
            && numbered
                .output()
                .is_none_or(|output| self.outputs.iter().any(|record| record.id == output))
    }
}

#[cfg(test)]
mod tests {
    use super::OriginPlacement;
    use crate::desktop::{DesktopState, OutputDescriptor, WorkspaceId};
    use crate::layout::LayoutRect;

    fn workspace(number: u8) -> WorkspaceId {
        WorkspaceId::from_number(number).expect("valid workspace number")
    }

    fn desktop() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "only",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        desktop
    }

    #[test]
    fn a_pending_window_opens_hidden_where_its_launch_ran() {
        let mut desktop = desktop();
        let origin = desktop.spawn_origin_workspace();
        assert!(desktop.switch_workspace(workspace(2)));
        let resident = desktop.create_view(false).expect("view");
        assert!(desktop.map_view(resident));

        let launched = desktop.create_view(false).expect("view");
        assert_eq!(
            desktop.place_unmapped_at_origin(launched, origin),
            Some(OriginPlacement::Moved)
        );
        assert!(desktop.map_view(launched));
        assert_eq!(desktop.workspace_for_view(launched), Some(origin));
        // placement is not focus: the workspace the user moved to stays shown
        assert!(!desktop.is_visible(launched));
        assert_eq!(desktop.focused(), Some(resident));
        // and a mapped window is no longer the token's to place
        assert_eq!(desktop.place_unmapped_at_origin(launched, origin), None);
    }

    #[test]
    fn a_shown_special_workspace_is_the_spawn_origin() {
        let mut desktop = desktop();
        assert!(desktop.toggle_special_workspace(&sweets_config::SpecialName::default()));

        assert!(desktop.spawn_origin_workspace().is_special());
    }

    #[test]
    fn an_origin_that_no_longer_exists_keeps_the_current_selection() {
        let mut desktop = desktop();
        assert!(desktop.switch_workspace(workspace(5)));
        let origin = desktop.spawn_origin_workspace();
        assert!(desktop.switch_workspace(workspace(2)));
        assert!(desktop.replace_workspace_count(3));

        let launched = desktop.create_view(false).expect("view");
        assert_eq!(
            desktop.place_unmapped_at_origin(launched, origin),
            Some(OriginPlacement::Stale)
        );
        assert_eq!(
            desktop.workspace_for_view(launched),
            Some(workspace(2).into())
        );
    }
}
