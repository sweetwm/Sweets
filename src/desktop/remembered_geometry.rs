use super::{
    DesktopState, ViewId, ViewLifecycle, ViewMode, ViewPresentation,
    floating::geometry::clamp_contained,
};
use crate::layout::LayoutRect;

/// what a closing view leaves behind for its app on one output
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ClosingGeometry {
    /// floating rectangle relative to the output's work area
    Floating(LayoutRect),
    Tiled,
}

impl DesktopState {
    /// stable name for the output a view sits on, EDID first
    pub(crate) fn remembered_output_key(&self, id: ViewId) -> Option<String> {
        let output = self.output_id_for_workspace(self.view(id)?.workspace)?;
        let identity = &self
            .outputs
            .iter()
            .find(|record| record.id == output)?
            .monitor_identity;
        Some(match (&identity.make, &identity.model, &identity.serial) {
            (Some(make), Some(model), Some(serial)) => format!("edid:{make}/{model}/{serial}"),
            _ => format!("connector:{}", identity.connector),
        })
    }

    /// the geometry a mapped view would leave behind if it closed now
    pub(crate) fn closing_geometry(&self, id: ViewId) -> Option<ClosingGeometry> {
        if self.is_scratchpad(id) {
            return None;
        }
        let view = self.view(id)?;
        if view.lifecycle != ViewLifecycle::Mapped {
            return None;
        }
        if view.mode == ViewMode::Tiled {
            return Some(ClosingGeometry::Tiled);
        }
        // the same choice unmap makes: a covered or minimized view keeps its
        // floating rectangle, an ordinary one is wherever it is drawn
        let current = view.presentation == ViewPresentation::Normal && !view.minimized;
        let geometry = current
            .then_some(view.target)
            .flatten()
            .or(view.floating_geometry)?;
        let bounds = self.bounds_for_workspace(view.workspace)?;
        let contained = clamp_contained(geometry, bounds);
        Some(ClosingGeometry::Floating(LayoutRect::new(
            (
                contained.location.0 - bounds.location.0,
                contained.location.1 - bounds.location.1,
            ),
            contained.size,
        )))
    }

    /// floats an unmapped view at a work-area-relative rectangle
    pub(crate) fn restore_floating_geometry(&mut self, id: ViewId, relative: LayoutRect) -> bool {
        let Some(bounds) = self
            .view(id)
            .filter(|view| view.lifecycle == ViewLifecycle::Unmapped)
            .and_then(|view| self.bounds_for_workspace(view.workspace))
        else {
            return false;
        };
        let geometry = LayoutRect::new(
            (
                bounds.location.0.saturating_add(relative.location.0),
                bounds.location.1.saturating_add(relative.location.1),
            ),
            relative.size,
        );
        let geometry = clamp_contained(self.bounded_floating_geometry(id, geometry), bounds);
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        view.mode = ViewMode::Floating;
        view.floating_geometry = Some(geometry);
        true
    }
}
