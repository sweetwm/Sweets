use crate::layout::{self, LayoutRect, MasterRatio};

mod floating;
mod navigation;

pub(crate) use floating::{GrabKind, ResizeEdge};
pub(crate) use navigation::{CycleDirection, Direction, ResizeDirection};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct ViewId(u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ViewLifecycle {
    Unmapped,
    Mapped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ViewMode {
    Tiled,
    Floating,
}

struct ViewRecord {
    id: ViewId,
    lifecycle: ViewLifecycle,
    mode: ViewMode,
    target: Option<LayoutRect>,
    floating_geometry: Option<LayoutRect>,
}

pub(crate) struct DesktopState {
    views: Vec<ViewRecord>,
    stacking: Vec<ViewId>,
    focus_history: Vec<ViewId>,
    output_bounds: Option<LayoutRect>,
    focused: Option<ViewId>,
    master_ratio: MasterRatio,
    next_view_id: u64,
}

impl Default for DesktopState {
    fn default() -> Self {
        Self {
            views: Vec::new(),
            stacking: Vec::new(),
            focus_history: Vec::new(),
            output_bounds: None,
            focused: None,
            master_ratio: MasterRatio::default(),
            next_view_id: 1,
        }
    }
}

impl DesktopState {
    pub(crate) fn create_view(&mut self, floating: bool) -> Option<ViewId> {
        let next = self.next_view_id.checked_add(1)?;
        let id = ViewId(self.next_view_id);
        self.next_view_id = next;
        let mode = if floating {
            ViewMode::Floating
        } else {
            ViewMode::Tiled
        };
        let floating_geometry = floating
            .then(|| self.output_bounds.map(floating::initial_geometry))
            .flatten();
        self.views.push(ViewRecord {
            id,
            lifecycle: ViewLifecycle::Unmapped,
            mode,
            target: None,
            floating_geometry,
        });
        Some(id)
    }

    pub(crate) fn remove_view(&mut self, id: ViewId) -> bool {
        let Some(index) = self.views.iter().position(|view| view.id == id) else {
            return false;
        };

        let view = self.views.remove(index);
        self.stacking.retain(|stacked| *stacked != id);
        self.focus_history.retain(|focused| *focused != id);
        if self.focused == Some(id) {
            self.focused = None;
        }
        self.repair_focus();
        self.retile();
        view.lifecycle == ViewLifecycle::Mapped
    }

    pub(crate) fn map_view(&mut self, id: ViewId) -> bool {
        let Some(index) = self.views.iter().position(|view| view.id == id) else {
            return false;
        };
        if self.views[index].lifecycle == ViewLifecycle::Mapped {
            return false;
        }

        let mut view = self.views.remove(index);
        view.lifecycle = ViewLifecycle::Mapped;
        self.views.insert(0, view);
        self.raise(id);
        self.remember_focus(id);
        self.retile();
        true
    }

    pub(crate) fn unmap_view(&mut self, id: ViewId) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.lifecycle == ViewLifecycle::Unmapped {
            return false;
        }

        view.lifecycle = ViewLifecycle::Unmapped;
        if view.mode == ViewMode::Floating {
            view.floating_geometry = view.target;
        }
        view.target = None;
        self.stacking.retain(|stacked| *stacked != id);
        self.focus_history.retain(|focused| *focused != id);
        if self.focused == Some(id) {
            self.focused = None;
        }
        self.repair_focus();
        self.retile();
        true
    }

    pub(crate) fn focus(&mut self, id: ViewId) -> bool {
        if !self.is_mapped(id) {
            return false;
        }

        let changed =
            self.focused != Some(id) || self.stacking.last().is_some_and(|stacked| *stacked != id);
        self.remember_focus(id);
        self.raise(id);
        changed
    }

    pub(crate) fn repair_focus(&mut self) {
        if self.focused.is_some_and(|focused| self.is_mapped(focused)) {
            return;
        }
        self.focused = self
            .focus_history
            .iter()
            .rev()
            .copied()
            .find(|id| self.is_mapped(*id))
            .or_else(|| {
                self.views
                    .iter()
                    .find(|view| view.lifecycle == ViewLifecycle::Mapped)
                    .map(|view| view.id)
            });
    }

    pub(crate) fn set_output_bounds(&mut self, bounds: Option<LayoutRect>) -> bool {
        if self.output_bounds == bounds {
            return false;
        }
        self.output_bounds = bounds;
        if let Some(bounds) = bounds {
            for view in &mut self.views {
                if let Some(geometry) = view.floating_geometry {
                    view.floating_geometry = Some(floating::clamp_recoverable(geometry, bounds));
                }
            }
        }
        self.retile();
        true
    }

    pub(crate) fn target(&self, id: ViewId) -> Option<LayoutRect> {
        self.views
            .iter()
            .find(|view| view.id == id)
            .and_then(|view| view.target)
    }

    pub(crate) fn initial_target(&self, id: ViewId) -> Option<LayoutRect> {
        let view = self.views.iter().find(|view| view.id == id)?;
        if view.mode == ViewMode::Floating {
            return view
                .floating_geometry
                .or_else(|| self.output_bounds.map(floating::initial_geometry));
        }
        let mapped_count = self
            .views
            .iter()
            .filter(|view| view.lifecycle == ViewLifecycle::Mapped && view.mode == ViewMode::Tiled)
            .count();
        layout::master_stack(
            self.output_bounds?,
            mapped_count.saturating_add(1),
            self.master_ratio,
        )
        .into_iter()
        .next()
    }

    pub(crate) fn output_bounds(&self) -> Option<LayoutRect> {
        self.output_bounds
    }

    pub(crate) fn focused(&self) -> Option<ViewId> {
        self.focused
    }

    pub(crate) fn is_mapped(&self, id: ViewId) -> bool {
        self.views
            .iter()
            .any(|view| view.id == id && view.lifecycle == ViewLifecycle::Mapped)
    }

    pub(crate) fn is_floating(&self, id: ViewId) -> bool {
        self.views
            .iter()
            .find(|view| view.id == id)
            .is_some_and(|view| view.mode == ViewMode::Floating)
    }

    pub(crate) fn stacking_top_to_bottom(&self) -> impl Iterator<Item = ViewId> + '_ {
        let mut ordered = self
            .stacking
            .iter()
            .rev()
            .copied()
            .filter(|id| self.is_floating(*id))
            .collect::<Vec<_>>();
        ordered.extend(
            self.stacking
                .iter()
                .rev()
                .copied()
                .filter(|id| !self.is_floating(*id)),
        );
        ordered.into_iter()
    }

    fn raise(&mut self, id: ViewId) {
        self.stacking.retain(|stacked| *stacked != id);
        self.stacking.push(id);
    }

    fn remember_focus(&mut self, id: ViewId) {
        self.focus_history.retain(|focused| *focused != id);
        self.focus_history.push(id);
        self.focused = Some(id);
    }

    fn retile(&mut self) {
        let mapped_count = self
            .views
            .iter()
            .filter(|view| view.lifecycle == ViewLifecycle::Mapped && view.mode == ViewMode::Tiled)
            .count();
        let targets = self
            .output_bounds
            .map(|bounds| layout::master_stack(bounds, mapped_count, self.master_ratio))
            .unwrap_or_default();
        let mut targets = targets.into_iter();

        for view in &mut self.views {
            view.target = match (view.lifecycle, view.mode) {
                (ViewLifecycle::Mapped, ViewMode::Tiled) => targets.next(),
                (ViewLifecycle::Mapped, ViewMode::Floating) => view
                    .floating_geometry
                    .or_else(|| self.output_bounds.map(floating::initial_geometry)),
                (ViewLifecycle::Unmapped, _) => None,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DesktopState, ViewId};
    use crate::layout::LayoutRect;

    #[test]
    fn newest_map_becomes_master_and_survivor_reclaims_output() {
        let mut desktop = DesktopState::default();
        desktop.set_output_bounds(Some(LayoutRect::new((0, 0), (800, 600))));
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        let second = desktop.create_view(false).unwrap_or(ViewId(0));

        assert!(desktop.map_view(first));
        assert_eq!(
            desktop.target(first),
            Some(LayoutRect::new((0, 0), (800, 600)))
        );

        assert!(desktop.map_view(second));
        assert_eq!(
            desktop.target(second),
            Some(LayoutRect::new((0, 0), (400, 600)))
        );
        assert_eq!(
            desktop.target(first),
            Some(LayoutRect::new((400, 0), (400, 600)))
        );
        assert_eq!(desktop.focused(), Some(second));

        assert!(desktop.unmap_view(second));
        assert_eq!(
            desktop.target(first),
            Some(LayoutRect::new((0, 0), (800, 600)))
        );
        assert_eq!(desktop.focused(), Some(first));
    }
}
