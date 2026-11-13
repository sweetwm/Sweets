//! inactive output placements; live floating geometry remains authoritative
use super::{DesktopState, OutputId};
use crate::desktop::floating::geometry::{clamp_contained, position_geometry, resolve_length};
use crate::{desktop::ViewId, layout::LayoutRect};

#[derive(Clone)]
pub(super) struct Placement {
    output: OutputId,
    view: ViewId,
    bounds: LayoutRect,
    geometry: LayoutRect,
}

impl DesktopState {
    pub(in crate::desktop) fn remember_scratchpad_grab_origin(&mut self, id: ViewId) {
        let Some(workspace) = self.workspace_for_view(id) else {
            return;
        };
        let Some(index) = self
            .scratchpads
            .iter()
            .position(|entry| entry.workspace.id == workspace)
        else {
            return;
        };
        let (Some(output), Some(bounds)) = (
            self.scratchpads[index].geometry_output,
            self.scratchpads[index].workspace.last_bounds,
        ) else {
            return;
        };
        let members = self
            .views
            .iter()
            .filter(|view| view.workspace == workspace)
            .filter_map(|view| {
                view.floating_geometry.map(|geometry| Placement {
                    output,
                    view: view.id,
                    bounds,
                    geometry,
                })
            })
            .collect::<Vec<_>>();
        self.scratchpads[index]
            .placements
            .retain(|held| held.output != output);
        self.scratchpads[index].placements.extend(members);
    }

    pub(super) fn restore_scratchpad_placement(
        &mut self,
        index: usize,
        output: OutputId,
        bounds: Option<LayoutRect>,
    ) {
        let workspace = self.scratchpads[index].workspace.id;
        let previous = self.scratchpads[index].workspace.last_bounds;
        let previous_output = self.scratchpads[index].geometry_output;
        let members = self
            .views
            .iter()
            .filter(|view| view.workspace == workspace)
            .map(|view| (view.id, view.floating_geometry))
            .collect::<Vec<_>>();
        self.scratchpads[index].placements.retain(|placement| {
            self.output_memory
                .iter()
                .any(|output| output.id == placement.output)
                && members.iter().any(|(view, _)| *view == placement.view)
        });
        if previous_output != Some(output) {
            for &(view, geometry) in &members {
                if let (Some(output), Some(bounds), Some(geometry)) =
                    (previous_output, previous, geometry)
                {
                    let placements = &mut self.scratchpads[index].placements;
                    placements.retain(|held| held.output != output || held.view != view);
                    placements.push(Placement {
                        output,
                        view,
                        bounds,
                        geometry,
                    });
                }
            }
        }
        if let Some(bounds) = bounds {
            for (id, current) in members {
                let held = (previous_output != Some(output))
                    .then(|| {
                        self.scratchpads[index]
                            .placements
                            .iter()
                            .find(|held| held.output == output && held.view == id)
                    })
                    .flatten();
                let source = held
                    .map(|held| (held.geometry, held.bounds))
                    .or_else(|| current.zip(previous));
                if source.is_none()
                    && self.scratchpads[index].root == Some(id)
                    && let Some(definition) = self.scratchpads[index].definition.as_ref()
                {
                    let size = definition.size();
                    let content = self.effective_size_hints(id).constrain((
                        resolve_length(size.width(), bounds.size.0),
                        resolve_length(size.height(), bounds.size.1),
                    ));
                    let border = self.border_width(id).saturating_mul(2);
                    let geometry = position_geometry(
                        bounds,
                        self.full_bounds_for_workspace(workspace),
                        (
                            content.0.saturating_add(border),
                            content.1.saturating_add(border),
                        ),
                        definition.position(),
                        None,
                    );
                    let geometry =
                        clamp_contained(self.bounded_floating_geometry(id, geometry), bounds);
                    if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
                        view.floating_geometry = Some(geometry);
                    }
                }
                if let Some((geometry, previous)) = source {
                    let geometry =
                        super::super::floating::translate_recoverable(geometry, previous, bounds);
                    let geometry = self.bounded_floating_geometry(id, geometry);
                    if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
                        view.floating_geometry = Some(geometry);
                    }
                }
            }
        }
        self.scratchpads[index].geometry_output = Some(output);
    }
}
