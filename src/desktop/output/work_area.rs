use tracing::debug;

use crate::{
    desktop::{DesktopState, OutputId, OutputRecord, ViewMode, WorkspaceRef, floating},
    layout::{LayoutEdges, LayoutRect},
};

impl OutputRecord {
    pub(in crate::desktop) fn bounds_for_workspace(&self, workspace: WorkspaceRef) -> LayoutRect {
        if workspace.is_special() {
            self.bounds
        } else {
            self.work_area
        }
    }
}

impl DesktopState {
    pub(crate) fn set_output_work_areas(&mut self, work_areas: &[(String, LayoutRect)]) -> bool {
        let sources = self
            .outputs
            .iter()
            .map(|output| (output.id, work_area_source(output, work_areas)))
            .collect::<Vec<_>>();
        self.apply_work_area_sources(sources)
    }

    /// whether these reported work areas would change any output's usable area
    pub(crate) fn work_areas_change_usable_area(
        &self,
        work_areas: &[(String, LayoutRect)],
    ) -> bool {
        self.outputs.iter().any(|output| {
            self.struts_for_output(&output.name)
                .inset(work_area_source(output, work_areas))
                != output.work_area
        })
    }

    /// installs a new reserved margin, re-deriving every output's work area
    pub(crate) fn replace_struts(&mut self, struts: LayoutEdges) -> bool {
        if self.struts == struts {
            return false;
        }
        self.struts = struts;
        let sources = self
            .outputs
            .iter()
            .map(|output| (output.id, output.work_area_source))
            .collect::<Vec<_>>();
        self.apply_work_area_sources(sources)
    }

    /// applies struts to each output's reported work area and retiles what moved
    pub(in crate::desktop) fn apply_work_area_sources(
        &mut self,
        sources: Vec<(OutputId, LayoutRect)>,
    ) -> bool {
        let mut changes = Vec::new();
        for (output_id, source) in sources {
            let struts = self
                .outputs
                .iter()
                .find(|output| output.id == output_id)
                .map(|output| self.struts_for_output(&output.name));
            let (Some(struts), Some(output)) = (
                struts,
                self.outputs
                    .iter_mut()
                    .find(|output| output.id == output_id),
            ) else {
                continue;
            };
            let area = struts.inset(source);
            output.work_area_source = source;
            if area == output.work_area {
                continue;
            }
            if !struts.fits(source) {
                debug!(
                    output = output.name,
                    ?source,
                    ?area,
                    "clamped struts that the work area cannot hold"
                );
            }
            output.work_area = area;
            changes.push((output.id, output.workspace, area));
        }
        if changes.is_empty() {
            return false;
        }

        for (output, numbered, area) in changes {
            let workspaces =
                numbered
                    .map(WorkspaceRef::from)
                    .into_iter()
                    .chain(self.scratchpad_refs().filter(|workspace| {
                        self.output_id_for_workspace(*workspace) == Some(output)
                    }))
                    .collect::<Vec<_>>();
            for workspace in workspaces {
                for view in self
                    .views
                    .iter_mut()
                    .filter(|view| view.workspace == workspace && view.mode == ViewMode::Floating)
                {
                    if let Some(geometry) = view.floating_geometry {
                        view.floating_geometry = Some(floating::clamp_recoverable(geometry, area));
                    }
                }
                if let Some(record) = self.workspace_mut(workspace) {
                    record.last_bounds = Some(area);
                }
                self.retile_workspace(workspace);
            }
        }
        true
    }
}

/// carries an output's pre-strut work area onto its new bounds
pub(super) fn translated_work_area(output: &OutputRecord, bounds: LayoutRect) -> LayoutRect {
    let source = output.work_area_source;
    let translated = LayoutRect::new(
        (
            bounds
                .location
                .0
                .saturating_add(source.location.0.saturating_sub(output.bounds.location.0)),
            bounds
                .location
                .1
                .saturating_add(source.location.1.saturating_sub(output.bounds.location.1)),
        ),
        source.size,
    );
    contained_work_area(bounds, translated)
}

/// the pre-strut work area an output takes from the reported layer scene
fn work_area_source(output: &OutputRecord, work_areas: &[(String, LayoutRect)]) -> LayoutRect {
    let requested = work_areas
        .iter()
        .find_map(|(name, area)| (name == &output.name).then_some(*area))
        .unwrap_or(output.bounds);
    contained_work_area(output.bounds, requested)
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
