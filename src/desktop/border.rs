use super::{DesktopState, ViewId, ViewLifecycle, ViewMode, ViewPresentation};
use crate::layout::LayoutRect;

impl DesktopState {
    pub(crate) fn content_target(&self, id: ViewId) -> Option<LayoutRect> {
        let target = self.target(id)?;
        Some(target.inset(self.border_width(id)))
    }

    pub(crate) fn border_width(&self, id: ViewId) -> i32 {
        let Some(view) = self.view(id) else {
            return 0;
        };
        if view.presentation == ViewPresentation::Fullscreen {
            return 0;
        }
        if self.border.smart
            && view.mode == ViewMode::Tiled
            && self.mapped_tiled_count(view.workspace, Some(id)) == 1
        {
            return 0;
        }
        self.border.width
    }

    pub(crate) fn initial_content_target(&self, id: ViewId) -> Option<LayoutRect> {
        let target = self.initial_target(id)?;
        let view = self.view(id)?;
        let sole_pending_tile = self.border.smart
            && view.mode == ViewMode::Tiled
            && self
                .mapped_tiled_count(view.workspace, None)
                .saturating_add(1)
                == 1;
        Some(target.inset(if sole_pending_tile {
            0
        } else {
            self.border.width
        }))
    }

    pub(crate) fn is_urgent(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| view.urgent)
    }

    pub(crate) fn set_urgent(&mut self, id: ViewId) -> bool {
        if self.focused() == Some(id) {
            return false;
        }
        let Some(view) = self
            .views
            .iter_mut()
            .find(|view| view.id == id && view.lifecycle == ViewLifecycle::Mapped && !view.urgent)
        else {
            return false;
        };
        view.urgent = true;
        true
    }

    fn mapped_tiled_count(&self, workspace: super::WorkspaceId, include: Option<ViewId>) -> usize {
        self.workspace(workspace)
            .map(|workspace| {
                workspace
                    .tiled_order
                    .iter()
                    .filter(|candidate| {
                        self.participates_in_tiled_layout(**candidate)
                            || (include == Some(**candidate)
                                && self.participates_in_layout(**candidate))
                    })
                    .count()
            })
            .unwrap_or(0)
    }
}
