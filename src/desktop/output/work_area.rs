use crate::{
    desktop::{DesktopState, OutputRecord, ViewMode, WorkspaceRef, floating},
    layout::LayoutRect,
};

impl DesktopState {
    pub(crate) fn set_output_work_areas(&mut self, work_areas: &[(String, LayoutRect)]) -> bool {
        let changes = self
            .outputs
            .iter()
            .filter_map(|output| {
                let requested = work_areas
                    .iter()
                    .find_map(|(name, area)| (name == &output.name).then_some(*area))
                    .unwrap_or(output.bounds);
                let area = contained_work_area(output.bounds, requested);
                (area != output.work_area).then_some((output.id, output.workspace, area))
            })
            .collect::<Vec<_>>();
        if changes.is_empty() {
            return false;
        }

        for (output_id, workspace, area) in changes {
            if let Some(output) = self
                .outputs
                .iter_mut()
                .find(|output| output.id == output_id)
            {
                output.work_area = area;
            }
            let Some(workspace) = workspace else {
                continue;
            };
            for view in self
                .views
                .iter_mut()
                .filter(|view| view.workspace == WorkspaceRef::from(workspace))
                .filter(|view| view.mode == ViewMode::Floating)
            {
                if let Some(geometry) = view.floating_geometry {
                    view.floating_geometry = Some(floating::clamp_recoverable(geometry, area));
                }
            }
            if let Some(record) = self.workspace_mut(workspace.into()) {
                record.last_bounds = Some(area);
            }
            self.retile_workspace(workspace.into());
            if self.special_output == Some(output_id) {
                self.special_workspace.last_bounds = Some(area);
                self.retile_workspace(WorkspaceRef::Special);
            }
        }
        true
    }
}

pub(super) fn translated_work_area(output: &OutputRecord, bounds: LayoutRect) -> LayoutRect {
    let translated = LayoutRect::new(
        (
            bounds.location.0.saturating_add(
                output
                    .work_area
                    .location
                    .0
                    .saturating_sub(output.bounds.location.0),
            ),
            bounds.location.1.saturating_add(
                output
                    .work_area
                    .location
                    .1
                    .saturating_sub(output.bounds.location.1),
            ),
        ),
        output.work_area.size,
    );
    contained_work_area(bounds, translated)
}

fn contained_work_area(bounds: LayoutRect, area: LayoutRect) -> LayoutRect {
    let left = area.location.0.max(bounds.location.0);
    let top = area.location.1.max(bounds.location.1);
    let right = area
        .location
        .0
        .saturating_add(area.size.0.max(0))
        .min(bounds.location.0.saturating_add(bounds.size.0.max(0)))
        .max(left);
    let bottom = area
        .location
        .1
        .saturating_add(area.size.1.max(0))
        .min(bounds.location.1.saturating_add(bounds.size.1.max(0)))
        .max(top);
    LayoutRect::new((left, top), (right - left, bottom - top))
}
