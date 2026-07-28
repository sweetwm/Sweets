use super::{DesktopState, ViewId, ViewLifecycle, ViewPresentation, WorkspaceId};
use crate::layout::LayoutRect;

impl DesktopState {
    pub(crate) fn is_fullscreen(&self, id: ViewId) -> bool {
        self.view(id)
            .is_some_and(|view| view.presentation == ViewPresentation::Fullscreen)
    }

    pub(crate) fn set_fullscreen(
        &mut self,
        id: ViewId,
        requested_output: Option<&str>,
        fullscreen: bool,
    ) -> bool {
        let Some(index) = self.views.iter().position(|view| view.id == id) else {
            return false;
        };
        let requested_workspace = requested_output.and_then(|name| {
            self.outputs
                .iter()
                .find(|output| output.name == name)
                .and_then(|output| output.workspace)
        });
        let current_workspace = self.views[index].workspace;
        let mut changed = false;

        if fullscreen
            && let Some(target) = requested_workspace
            && target != current_workspace
        {
            changed |= self.move_view_between_workspaces(id, target, None);
        }

        let workspace = self.views[index].workspace;
        let next = if fullscreen {
            ViewPresentation::Fullscreen
        } else {
            ViewPresentation::Normal
        };
        if self.views[index].presentation == next {
            return changed;
        }

        if fullscreen {
            for view in self.views.iter_mut().filter(|view| {
                view.workspace == workspace
                    && view.lifecycle == ViewLifecycle::Mapped
                    && view.id != id
            }) {
                view.presentation = ViewPresentation::Normal;
            }
            if self.views[index].lifecycle == ViewLifecycle::Mapped {
                self.remember_focus(workspace, id);
            }
        }
        self.views[index].presentation = next;
        self.retile_workspace(workspace);
        self.repair_workspace_focus(workspace);
        true
    }

    pub(crate) fn fullscreen_output_names(&self) -> Vec<&str> {
        self.outputs
            .iter()
            .filter(|output| {
                output
                    .workspace
                    .is_some_and(|workspace| self.fullscreen_for_workspace(workspace).is_some())
            })
            .map(|output| output.name.as_str())
            .collect()
    }

    pub(crate) fn fullscreen_at(&self, point: (f64, f64)) -> bool {
        self.outputs.iter().any(|output| {
            contains(output.bounds, point)
                && output
                    .workspace
                    .is_some_and(|workspace| self.fullscreen_for_workspace(workspace).is_some())
        })
    }

    pub(super) fn fullscreen_for_workspace(&self, workspace: WorkspaceId) -> Option<ViewId> {
        self.views
            .iter()
            .find(|view| {
                view.workspace == workspace
                    && view.lifecycle == ViewLifecycle::Mapped
                    && view.presentation == ViewPresentation::Fullscreen
            })
            .map(|view| view.id)
    }

    pub(super) fn fullscreen_target(&self, workspace: WorkspaceId) -> Option<LayoutRect> {
        self.full_bounds_for_workspace(workspace)
    }

    pub(super) fn exit_fullscreen(&mut self, workspace: WorkspaceId) -> bool {
        let Some(id) = self.fullscreen_for_workspace(workspace) else {
            return false;
        };
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        view.presentation = ViewPresentation::Normal;
        self.retile_workspace(workspace);
        true
    }
}

fn contains(bounds: LayoutRect, point: (f64, f64)) -> bool {
    point.0 >= f64::from(bounds.location.0)
        && point.0 < f64::from(bounds.location.0.saturating_add(bounds.size.0))
        && point.1 >= f64::from(bounds.location.1)
        && point.1 < f64::from(bounds.location.1.saturating_add(bounds.size.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::OutputDescriptor;

    #[test]
    fn fullscreen_hides_siblings_and_restores_tiled_and_floating_state() {
        let mut desktop = DesktopState::default();
        let full = LayoutRect::new((0, 0), (1000, 800));
        let work = LayoutRect::new((0, 40), (1000, 760));
        desktop.sync_outputs(vec![OutputDescriptor::test("main", full)]);
        assert!(desktop.set_output_work_areas(&[("main".to_owned(), work)]));

        let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        let sibling = desktop.create_view(false).unwrap_or(ViewId(0));
        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(tiled));
        assert!(desktop.map_view(sibling));
        assert!(desktop.map_view(floating));
        assert!(desktop.focus(tiled));
        let tiled_target = desktop.target(tiled);
        let sibling_target = desktop.target(sibling);

        assert!(desktop.set_fullscreen(tiled, None, true));
        assert_eq!(desktop.target(tiled), Some(full));
        assert!(!desktop.is_visible(sibling));
        assert!(!desktop.is_visible(floating));
        assert_eq!(
            desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
            vec![tiled]
        );
        assert!(!desktop.focus(sibling));
        assert!(!desktop.cycle_focus(crate::desktop::CycleDirection::Next));
        assert!(!desktop.toggle_focused_floating((640, 480)));

        assert!(desktop.set_fullscreen(tiled, None, false));
        assert_eq!(desktop.target(tiled), tiled_target);
        assert_eq!(desktop.target(sibling), sibling_target);
        assert!(!desktop.is_floating(tiled));
        assert!(desktop.is_visible(sibling));

        assert!(desktop.focus(floating));
        let floating_target = desktop.target(floating);
        assert!(desktop.set_fullscreen(floating, None, true));
        assert_eq!(desktop.target(floating), Some(full));
        assert!(!desktop.sync_floating_committed_size(floating, (900, 700)));
        assert!(desktop.set_fullscreen(floating, None, false));
        assert_eq!(desktop.target(floating), floating_target);
        assert!(desktop.is_floating(floating));
    }

    #[test]
    fn workspace_switch_preserves_fullscreen_but_orphaned_output_exits_it() {
        let mut desktop = DesktopState::default();
        let left = LayoutRect::new((0, 0), (800, 600));
        let right = LayoutRect::new((800, 0), (1200, 900));
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", left),
            OutputDescriptor::test("right", right),
        ]);
        let view = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));

        assert!(desktop.set_fullscreen(view, Some("right"), true));
        assert_eq!(desktop.output_name_for_view(view), Some("right"));
        assert_eq!(desktop.target(view), Some(right));
        assert_eq!(desktop.selected_output_name(), Some("left"));

        let workspace_two = WorkspaceId::from_number(2).unwrap_or(WorkspaceId(1));
        assert!(desktop.switch_workspace(workspace_two));
        let workspace_three = WorkspaceId::from_number(3).unwrap_or(WorkspaceId(1));
        assert!(desktop.switch_workspace(workspace_three));
        assert!(desktop.is_fullscreen(view));
        assert!(!desktop.is_visible(view));

        assert!(desktop.switch_workspace(workspace_two));
        assert!(desktop.is_fullscreen(view));
        assert!(desktop.is_visible(view));
        assert_eq!(desktop.target(view), Some(right));

        let workspace_one = WorkspaceId::from_number(1).unwrap_or(WorkspaceId(1));
        assert!(desktop.switch_workspace(workspace_one));
        desktop.sync_outputs(vec![OutputDescriptor::test("left", left)]);
        assert!(!desktop.is_fullscreen(view));
    }
}
