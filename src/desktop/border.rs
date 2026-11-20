use super::{DesktopState, ViewId, ViewMode, ViewPresentation};
use crate::layout::LayoutRect;

impl DesktopState {
    pub(crate) fn is_borderless(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| view.borderless)
    }

    pub(crate) fn content_target(&self, id: ViewId) -> Option<LayoutRect> {
        let target = self.target(id)?;
        Some(target.inset(self.border_width(id)))
    }

    pub(crate) fn border_width(&self, id: ViewId) -> i32 {
        let Some(view) = self.view(id) else {
            return 0;
        };
        if view.presentation == ViewPresentation::Fullscreen || self.is_maximized_to_edges(id) {
            return 0;
        }
        if view.borderless {
            return 0;
        }
        if self.border.smart
            && view.mode == ViewMode::Tiled
            && self.mapped_tiled_count(view.workspace, Some(id)) == 1
        {
            return 0;
        }
        self.configured_border_width(view)
    }

    pub(crate) fn smart_gaps_suppress_corner_radius(
        &self,
        id: ViewId,
        presented_outer: LayoutRect,
    ) -> bool {
        let Some(view) = self.view(id) else {
            return false;
        };
        if view.mode != ViewMode::Tiled || view.presentation != ViewPresentation::Normal {
            return false;
        }
        let Some(workspace) = self.workspace(view.workspace) else {
            return false;
        };
        let reserve = i32::from(view.tab_reservation.0) + i32::from(view.tab_reservation.1);
        let slot = LayoutRect::new(
            (
                presented_outer.location.0,
                presented_outer.location.1 - reserve,
            ),
            (presented_outer.size.0, presented_outer.size.1 + reserve),
        );
        self.gaps_for(workspace).smart_enabled() && workspace.last_bounds == Some(slot)
    }

    pub(crate) fn initial_content_target(&self, id: ViewId) -> Option<LayoutRect> {
        let target = self.initial_target(id)?;
        let view = self.view(id)?;
        let sole_pending_tile = self.border.smart
            && view.mode == ViewMode::Tiled
            && self
                .mapped_tiled_count(view.workspace, None)
                .saturating_add(usize::from(self.opening_group_target(id).is_none()))
                == 1;
        Some(target.inset(
            if sole_pending_tile || view.borderless || self.is_maximized_to_edges(id) {
                0
            } else {
                self.configured_border_width(view)
            },
        ))
    }

    pub(crate) fn prospective_tiled_content_size(&self, id: ViewId) -> Option<(i32, i32)> {
        let target = self
            .opening_group_target(id)
            .or_else(|| self.initial_tiled_target(id))?;
        let view = self.view(id)?;
        let sole_pending_tile = self.border.smart
            && self
                .mapped_tiled_count(view.workspace, None)
                .saturating_add(usize::from(self.opening_group_target(id).is_none()))
                == 1;
        Some(
            target
                .inset(if sole_pending_tile || view.borderless {
                    0
                } else {
                    self.configured_border_width(view)
                })
                .size,
        )
    }

    fn configured_border_width(&self, view: &super::ViewRecord) -> i32 {
        if let Some(width) = view.rule_border_width {
            return i32::from(width);
        }
        self.style_border_width(view)
    }

    pub(crate) fn set_rule_border_width(&mut self, id: ViewId, width: Option<u16>) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.rule_border_width == width {
            return false;
        }
        view.rule_border_width = width;
        let workspace = view.workspace;
        self.retile_workspace(workspace);
        true
    }

    pub(crate) fn set_borderless(&mut self, id: ViewId, borderless: bool) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.borderless == borderless {
            return false;
        }
        view.borderless = borderless;
        let workspace = view.workspace;
        self.retile_workspace(workspace);
        true
    }

    pub(crate) fn set_size_hints(&mut self, id: ViewId, hints: super::WindowSizeHints) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.size_hints == hints {
            return false;
        }
        view.size_hints = hints;
        true
    }

    pub(crate) fn is_urgent(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| view.urgent.is_some())
    }

    pub(crate) fn set_urgent(&mut self, id: ViewId) -> bool {
        self.set_urgent_state(id, true)
    }

    pub(crate) fn set_urgent_state(&mut self, id: ViewId, urgent: bool) -> bool {
        if urgent && self.focused() == Some(id) {
            return false;
        }
        // the index comes from this same vector and nothing mutates it before
        // the write, so the assignment cannot be out of bounds
        let Some(index) = self
            .views
            .iter()
            .position(|view| view.id == id && view.urgent.is_some() != urgent)
        else {
            return false;
        };
        self.views[index].urgent = urgent.then(|| {
            let mark = super::UrgencyMark(self.next_urgency_mark);
            self.next_urgency_mark = self.next_urgency_mark.saturating_add(1);
            mark
        });
        true
    }

    fn mapped_tiled_count(&self, workspace: super::WorkspaceRef, include: Option<ViewId>) -> usize {
        self.workspace(workspace)
            .map(|workspace| {
                self.project_tiled_order(&workspace.tiled_order, include, None)
                    .len()
            })
            .unwrap_or(0)
    }
}
