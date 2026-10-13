use tracing::debug;

#[cfg(test)]
use super::OutputDescriptor;
use super::workspace::FloatingMigration;
use super::{
    CycleDirection, DesktopState, Direction, OutputId, ViewId, ViewLifecycle, WorkspaceId,
};
use crate::layout::LayoutRect;

mod lifecycle;
mod placement;
mod work_area;
mod workspace_mode;
mod workspace_pin;

pub(crate) use placement::{
    OutputPlacement, OutputPlacementError, OutputPlacementInput, resolve_output_placements,
};
pub(super) use workspace_pin::workspace_pins;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OutputMoveWorkspace {
    Visible,
    KeepNumber,
}

impl DesktopState {
    /// every output that is showing a numbered workspace, with its bounds
    pub(crate) fn workspace_contexts(&self) -> Vec<(WorkspaceId, String, LayoutRect)> {
        self.outputs
            .iter()
            .filter_map(|output| {
                output
                    .workspace
                    .map(|workspace| (workspace, output.name.clone(), output.bounds))
            })
            .collect()
    }

    pub(crate) fn output_names_intersecting(&self, geometry: LayoutRect) -> Vec<String> {
        self.outputs
            .iter()
            .filter(|output| overlaps(output.bounds, geometry))
            .map(|output| output.name.clone())
            .collect()
    }

    pub(crate) fn preferred_output_intersecting(&self, geometry: LayoutRect) -> Option<String> {
        self.outputs
            .iter()
            .filter_map(|output| {
                overlap_area(output.bounds, geometry).map(|area| (area, output.name.as_str()))
            })
            .max_by_key(|(area, _)| *area)
            .map(|(_, name)| name.to_owned())
    }

    pub(super) fn output_workspace_at(
        &self,
        point: (f64, f64),
    ) -> Option<(OutputId, WorkspaceId, LayoutRect)> {
        self.outputs.iter().find_map(|output| {
            contains(output.bounds, point).then(|| {
                output
                    .workspace
                    .map(|workspace| (output.id, workspace, output.work_area))
            })?
        })
    }

    pub(crate) fn output_contains(&self, output_name: &str, geometry: LayoutRect) -> bool {
        self.outputs
            .iter()
            .find(|output| output.name == output_name)
            .is_some_and(|output| contains_rect(output.bounds, geometry))
    }

    /// how much of `geometry` currently occupies `output_name`.
    pub(crate) fn output_overlap_area(&self, output_name: &str, geometry: LayoutRect) -> i64 {
        self.outputs
            .iter()
            .find(|output| output.name == output_name)
            .and_then(|output| overlap_area(output.bounds, geometry))
            .unwrap_or(0)
    }

    /// returns the layout area after layer-shell exclusive zones are removed.
    pub(crate) fn output_work_area(&self, output_name: &str) -> Option<LayoutRect> {
        self.outputs
            .iter()
            .find(|output| output.name == output_name)
            .map(|output| output.work_area)
    }

    pub(crate) fn output_bounds(&self, output_name: &str) -> Option<LayoutRect> {
        self.outputs
            .iter()
            .find(|output| output.name == output_name)
            .map(|output| output.bounds)
    }

    pub(crate) fn selected_output_bounds(&self) -> Option<LayoutRect> {
        let selected = self.selected_output?;
        self.outputs
            .iter()
            .find(|output| output.id == selected)
            .map(|output| output.bounds)
    }

    pub(crate) fn select_output_at(&mut self, point: (f64, f64)) -> bool {
        let Some(output) = self
            .outputs
            .iter()
            .find(|output| contains(output.bounds, point))
            .map(|output| output.id)
        else {
            return false;
        };
        self.select_output(output)
    }

    /// selects an existing output by identity, including when it is already selected
    pub(crate) fn select_output_named(&mut self, name: &str) -> bool {
        let Some(output) = self
            .outputs
            .iter()
            .find(|output| output.name == name)
            .map(|output| output.id)
        else {
            return false;
        };
        self.select_output(output);
        true
    }

    /// Resolves against the current enabled topology, using the same name-order
    /// tie-break as workspace pins and opening rules.
    pub(crate) fn output_matching(
        &self,
        selector: &sweets_config::MonitorSelector,
    ) -> Option<&str> {
        self.outputs
            .iter()
            .filter(|output| selector.matches(&output.monitor_identity.borrowed()))
            .min_by(|left, right| left.name.cmp(&right.name))
            .map(|output| output.name.as_str())
    }

    pub(crate) fn focus_output_named(&mut self, name: &str) -> bool {
        let Some(output) = self.outputs.iter().find(|output| output.name == name) else {
            return false;
        };
        self.focus_output_id(output.id)
    }

    pub(crate) fn focus_output(&mut self, direction: Direction) -> bool {
        let Some(output) = self.adjacent_output(direction) else {
            return false;
        };
        self.focus_output_id(output)
    }

    /// focuses the next or previous monitor, wrapping at either end
    pub(crate) fn cycle_output_focus(&mut self, direction: CycleDirection) -> bool {
        let Some(output) = self.cycled_output(direction) else {
            debug!(?direction, "output cycle ignored: no other monitor");
            return false;
        };
        self.focus_output_id(output)
    }

    fn focus_output_id(&mut self, output: OutputId) -> bool {
        if let Some(visible) = self
            .visible_special
            .filter(|_| self.special_workspace_active())
        {
            self.show_special_workspace_on(visible.id, output)
        } else {
            self.select_output(output)
        }
    }

    pub(crate) fn move_focused_to_output(
        &mut self,
        direction: Direction,
        workspace: OutputMoveWorkspace,
    ) -> bool {
        let Some(output_id) = self.adjacent_output(direction) else {
            return false;
        };
        self.move_focused_to_output_id(output_id, Some(direction), workspace)
    }

    /// moves the focused window to the next or previous monitor
    pub(crate) fn cycle_focused_to_output(
        &mut self,
        direction: CycleDirection,
        workspace: OutputMoveWorkspace,
    ) -> bool {
        let Some(output_id) = self.cycled_output(direction) else {
            debug!(?direction, "output cycle ignored: no other monitor");
            return false;
        };
        // cycle names a monitor rather than an edge, so the window enters at
        // the destination layout's own slot
        self.move_focused_to_output_id(output_id, None, workspace)
    }

    pub(crate) fn move_focused_to_output_named(&mut self, name: &str) -> bool {
        let Some(output_id) = self
            .outputs
            .iter()
            .find(|output| output.name == name)
            .map(|output| output.id)
        else {
            return false;
        };
        // a name is not an edge, so the window enters at the layout's own slot
        self.move_focused_to_output_id(output_id, None, OutputMoveWorkspace::Visible)
    }

    fn move_focused_to_output_id(
        &mut self,
        output_id: OutputId,
        entering: Option<Direction>,
        policy: OutputMoveWorkspace,
    ) -> bool {
        let Some(visible) = self
            .outputs
            .iter()
            .find(|output| output.id == output_id)
            .and_then(|output| output.workspace)
        else {
            return false;
        };
        let workspace = match policy {
            OutputMoveWorkspace::Visible => visible,
            OutputMoveWorkspace::KeepNumber => {
                if self.workspace_mode != sweets_config::WorkspaceMode::PerMonitor {
                    return false;
                }
                let Some(number) = self
                    .focused()
                    .and_then(|view| self.workspace_for_view(view))
                    .and_then(|workspace| workspace.numbered())
                    .map(WorkspaceId::number)
                else {
                    return false;
                };
                let target = WorkspaceId::for_output(number, output_id);
                let Some(unscoped) = WorkspaceId::from_number(number) else {
                    return false;
                };
                // pin may assign this number to another connected output
                if self.resolve_workspace_request(unscoped, Some(output_id)) != Some(target)
                    || !self.workspace_enabled(target)
                {
                    return false;
                }
                target
            }
        };
        if !self.move_focused_between_workspaces_entering(
            workspace.into(),
            Some(output_id),
            entering,
        ) {
            return false;
        }
        if policy == OutputMoveWorkspace::KeepNumber {
            self.switch_workspace(workspace);
        }
        true
    }

    /// the monitor one step along the output registry, wrapping at either end
    pub(super) fn cycled_output(&self, direction: CycleDirection) -> Option<OutputId> {
        let current = self
            .selected_output
            .filter(|selected| self.outputs.iter().any(|output| output.id == *selected))
            .or_else(|| self.outputs.first().map(|output| output.id))?;
        let index = self
            .outputs
            .iter()
            .position(|output| output.id == current)?;
        let next = match direction {
            CycleDirection::Next => (index + 1) % self.outputs.len(),
            CycleDirection::Previous => (index + self.outputs.len() - 1) % self.outputs.len(),
        };
        self.outputs
            .get(next)
            .map(|output| output.id)
            .filter(|output| *output != current)
    }

    pub(crate) fn move_view_to_output(&mut self, view: ViewId, direction: Direction) -> bool {
        if !self.is_mapped(view) {
            return false;
        }
        let Some(source_output) = self.workspace_for_view(view).and_then(|workspace| {
            self.output_id_for_workspace(workspace)
                .or_else(|| workspace.numbered().and_then(WorkspaceId::output))
        }) else {
            return false;
        };
        let Some(output_id) = self.adjacent_output_from(source_output, direction) else {
            return false;
        };
        let Some(workspace) = self
            .outputs
            .iter()
            .find(|output| output.id == output_id)
            .and_then(|output| output.workspace)
        else {
            return false;
        };
        self.move_view_preserving_destination_focus(view, workspace.into(), Some(direction))
    }

    pub(crate) fn move_view_to_output_name(
        &mut self,
        view: ViewId,
        output_name: &str,
    ) -> Option<bool> {
        let workspace = self
            .outputs
            .iter()
            .find(|output| output.name == output_name)
            .and_then(|output| output.workspace)?;
        if self.output_name_for_view(view) == Some(output_name) {
            return Some(false);
        }
        Some(self.move_view_preserving_destination_focus(view, workspace.into(), None))
    }

    pub(crate) fn output_name_available(&self, output_name: &str) -> bool {
        self.outputs
            .iter()
            .any(|output| output.name == output_name && output.workspace.is_some())
    }

    pub(super) fn move_tiled_focused_across_output(&mut self, direction: Direction) -> bool {
        let Some(view_id) = self.focused().filter(|id| !self.is_floating(*id)) else {
            return false;
        };
        let Some(output_id) = self.adjacent_output(direction) else {
            return false;
        };
        let Some(workspace) = self
            .outputs
            .iter()
            .find(|output| output.id == output_id)
            .and_then(|output| output.workspace)
        else {
            return false;
        };
        let entry = self.entry_index(view_id, workspace.into(), Some(direction));
        let moved = self.move_view_between_workspaces_at(
            view_id,
            workspace.into(),
            Some(output_id),
            self.carry_group_entry(view_id, entry),
            FloatingMigration::Translate,
        );
        if moved {
            self.reveal_view(view_id);
        }
        moved
    }

    pub(super) fn focus_across_output(
        &mut self,
        direction: Direction,
        geometry: &[(ViewId, LayoutRect)],
    ) -> bool {
        let Some(output_id) = self.adjacent_output(direction) else {
            return false;
        };
        let current_rect = self.focused().and_then(|id| geometry_for(geometry, id));
        let workspace_id = self
            .outputs
            .iter()
            .find(|output| output.id == output_id)
            .and_then(|output| output.workspace);
        self.selected_output = Some(output_id);
        let Some(workspace_id) = workspace_id else {
            return true;
        };
        self.repair_workspace_focus(workspace_id.into());
        let target = self.cross_output_target(workspace_id, direction, current_rect, geometry);
        if let Some(target) = target {
            self.remember_focus(workspace_id.into(), target);
            self.raise_floating(workspace_id.into(), target);
            self.reveal_view(target);
        }
        true
    }

    fn select_output(&mut self, output: OutputId) -> bool {
        if self.selected_output == Some(output) {
            return false;
        }
        self.selected_output = Some(output);
        if let Some(special) = self
            .visible_special_ref()
            .filter(|_| self.special_output() == Some(output))
        {
            self.repair_workspace_focus(special);
            return true;
        }
        if let Some(workspace) = self
            .outputs
            .iter()
            .find(|candidate| candidate.id == output)
            .and_then(|output| output.workspace)
        {
            self.repair_workspace_focus(workspace.into());
        }
        true
    }

    pub(super) fn adjacent_output(&self, direction: Direction) -> Option<OutputId> {
        let current = self
            .selected_output
            .filter(|selected| self.outputs.iter().any(|output| output.id == *selected))
            .or_else(|| self.outputs.first().map(|output| output.id))?;
        self.adjacent_output_from(current, direction)
    }

    fn adjacent_output_from(&self, current: OutputId, direction: Direction) -> Option<OutputId> {
        let current = self.outputs.iter().find(|output| output.id == current)?;
        let current_center = center(current.bounds);
        self.outputs
            .iter()
            .filter(|output| output.id != current.id)
            .filter_map(|output| {
                let candidate = center(output.bounds);
                let along = direction.along(current_center, candidate);
                (along > 0).then(|| {
                    let inline = direction.cross_overlap(current.bounds, output.bounds);
                    let cost = if inline {
                        direction
                            .leading_edge_gap(current.bounds, output.bounds)
                            .max(0)
                    } else {
                        along.saturating_add(direction.cross_distance(current_center, candidate))
                    };
                    (
                        (
                            usize::from(!inline),
                            cost,
                            output.bounds.location,
                            output.id.0,
                        ),
                        output.id,
                    )
                })
            })
            .min_by_key(|(key, _)| *key)
            .map(|(_, output)| output)
    }

    fn cross_output_target(
        &self,
        workspace_id: WorkspaceId,
        direction: Direction,
        current: Option<LayoutRect>,
        geometry: &[(ViewId, LayoutRect)],
    ) -> Option<ViewId> {
        let workspace = self.workspace(workspace_id.into())?;
        if let Some(cover) = self.cover_for_workspace(workspace_id.into()) {
            return Some(cover);
        }
        let slots = self.tiled_projection(workspace_id.into());
        let candidates = slots
            .views()
            .chain(workspace.floating_stack.iter().copied())
            .filter(|id| {
                self.view(*id)
                    .is_some_and(|view| view.lifecycle == ViewLifecycle::Mapped && !view.minimized)
            })
            .collect::<Vec<_>>();
        let Some(current) = current else {
            return workspace.focused.or_else(|| candidates.first().copied());
        };
        let current_center = center(current);
        candidates
            .into_iter()
            .filter_map(|candidate| {
                // a strip column is one target, so its members tie on distance
                // and recency picks among them
                let candidate_center = center(self.column_span(candidate, geometry)?);
                let cross = direction.cross_distance(current_center, candidate_center);
                let recency = std::cmp::Reverse(self.focus_mark(candidate));
                // a column scrolled away is a real slot, but not one to land on
                // while something on screen would do
                let hidden = !self.is_visible(candidate);
                Some(((hidden, cross, recency), candidate))
            })
            .min_by_key(|(key, _)| *key)
            .map(|(_, candidate)| candidate)
            .or(workspace.focused)
    }
}

fn overlaps(first: LayoutRect, second: LayoutRect) -> bool {
    let first_right = first.location.0.saturating_add(first.size.0);
    let first_bottom = first.location.1.saturating_add(first.size.1);
    let second_right = second.location.0.saturating_add(second.size.0);
    let second_bottom = second.location.1.saturating_add(second.size.1);
    first.location.0 < second_right
        && second.location.0 < first_right
        && first.location.1 < second_bottom
        && second.location.1 < first_bottom
}

fn overlap_area(first: LayoutRect, second: LayoutRect) -> Option<i64> {
    if !overlaps(first, second) {
        return None;
    }
    let left = first.location.0.max(second.location.0);
    let top = first.location.1.max(second.location.1);
    let right = first
        .location
        .0
        .saturating_add(first.size.0)
        .min(second.location.0.saturating_add(second.size.0));
    let bottom = first
        .location
        .1
        .saturating_add(first.size.1)
        .min(second.location.1.saturating_add(second.size.1));
    Some(i64::from(right - left) * i64::from(bottom - top))
}

fn contains(bounds: LayoutRect, point: (f64, f64)) -> bool {
    point.0 >= f64::from(bounds.location.0)
        && point.0 < f64::from(bounds.location.0.saturating_add(bounds.size.0))
        && point.1 >= f64::from(bounds.location.1)
        && point.1 < f64::from(bounds.location.1.saturating_add(bounds.size.1))
}

fn contains_rect(bounds: LayoutRect, geometry: LayoutRect) -> bool {
    geometry.location.0 >= bounds.location.0
        && geometry.location.1 >= bounds.location.1
        && geometry.location.0.saturating_add(geometry.size.0)
            <= bounds.location.0.saturating_add(bounds.size.0)
        && geometry.location.1.saturating_add(geometry.size.1)
            <= bounds.location.1.saturating_add(bounds.size.1)
}

fn center(rect: LayoutRect) -> (i64, i64) {
    (
        i64::from(rect.location.0).saturating_add(i64::from(rect.size.0) / 2),
        i64::from(rect.location.1).saturating_add(i64::from(rect.size.1) / 2),
    )
}

fn geometry_for(geometry: &[(ViewId, LayoutRect)], id: ViewId) -> Option<LayoutRect> {
    geometry
        .iter()
        .find_map(|(candidate, rect)| (*candidate == id).then_some(*rect))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use super::*;

    fn output(name: &str, x: i32) -> OutputDescriptor {
        OutputDescriptor::test(name, LayoutRect::new((x, 0), (800, 600)))
    }

    fn identified_output(name: &str, x: i32, serial: &str) -> OutputDescriptor {
        output(name, x).with_monitor_identity(super::super::MonitorOutputIdentity {
            connector: name.to_owned(),
            make: Some("DEL".to_owned()),
            model: Some("Panel".to_owned()),
            serial: Some(serial.to_owned()),
        })
    }

    fn workspace(number: u8) -> WorkspaceId {
        WorkspaceId::from_number(number).unwrap_or(super::super::DEFAULT_WORKSPACE)
    }

    fn workspace_rules(source: &[u8]) -> sweets_config::Config {
        sweets_config::load_source(Path::new("workspace-pin-test.lua"), source)
            .unwrap_or_else(|error| panic!("test config must load: {error}"))
    }

    #[test]
    fn removed_selected_output_migrates_and_reconnect_restores_placement() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            output("left", 0),
            output("middle", 800),
            output("right", 1_600),
        ]);
        assert!(desktop.focus_output(Direction::Right));
        assert!(desktop.switch_workspace(workspace(4)));
        let view = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));

        desktop.sync_outputs(vec![output("left", 0), output("right", 1_600)]);
        assert_eq!(desktop.output_name_for_view(view), Some("left"));
        assert_eq!(desktop.focused(), Some(view));

        desktop.sync_outputs(vec![
            output("left", 0),
            output("middle", 800),
            output("right", 1_600),
        ]);
        assert_eq!(desktop.output_name_for_view(view), Some("middle"));
        assert_eq!(
            desktop
                .outputs
                .iter()
                .filter_map(|output| output.workspace)
                .collect::<HashSet<_>>()
                .len(),
            3
        );
        assert_eq!(
            desktop
                .outputs
                .iter()
                .find(|output| output.name == "left")
                .and_then(|output| output.workspace),
            Some(workspace(1))
        );
    }

    #[test]
    fn directional_focus_and_moves_cross_spatial_output_edges() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![output("left", 0), output("right", 800)]);
        let left = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(left));
        assert!(desktop.focus_output(Direction::Right));
        let right = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(right));

        assert!(desktop.select_output_at((100.0, 100.0)));
        let geometry = [left, right]
            .into_iter()
            .filter_map(|id| desktop.target(id).map(|rect| (id, rect)))
            .collect::<Vec<_>>();
        assert!(!desktop.focus_direction(Direction::Right, &geometry, false));
        assert_eq!(desktop.focused(), Some(left));
        assert!(desktop.focus_direction(Direction::Right, &geometry, true));
        assert_eq!(desktop.focused(), Some(right));

        assert!(desktop.move_focused_to_output(Direction::Left, OutputMoveWorkspace::Visible));
        assert_eq!(desktop.output_name_for_view(right), Some("left"));
        assert_eq!(desktop.focused(), Some(right));
        assert!(desktop.is_floating(right));
        assert!(desktop.target(right).is_some_and(|geometry| {
            geometry.location.0 >= 0
                && geometry.location.0 < 800
                && geometry.location.1 >= 0
                && geometry.location.1 < 600
        }));
    }

    #[test]
    fn keep_number_moves_to_hidden_per_monitor_workspace_and_reveals_it() {
        let mut desktop = DesktopState::default();
        assert!(desktop.replace_workspace_mode(sweets_config::WorkspaceMode::PerMonitor));
        desktop.sync_outputs(vec![output("left", 0), output("right", 800)]);
        assert!(desktop.switch_workspace(workspace(3)));
        let moved = desktop.create_view(false).expect("view");
        assert!(desktop.map_view(moved));
        let left_id = desktop.selected_output.expect("left output");

        assert!(desktop.focus_output(Direction::Right));
        assert!(desktop.switch_workspace(workspace(3)));
        let same_number_occupant = desktop.create_view(false).expect("view");
        assert!(desktop.map_view(same_number_occupant));
        assert!(desktop.switch_workspace(workspace(7)));
        let right_id = desktop.selected_output.expect("right output");
        let occupant = desktop.create_view(false).expect("view");
        assert!(desktop.map_view(occupant));
        assert!(desktop.focus_output(Direction::Left));

        assert!(desktop.move_focused_to_output(Direction::Right, OutputMoveWorkspace::KeepNumber));
        assert_eq!(
            desktop.workspace_for_view(moved),
            Some(WorkspaceId::for_output(3, right_id).into())
        );
        assert_eq!(
            desktop.workspace_on_output("right"),
            Some(WorkspaceId::for_output(3, right_id))
        );
        assert_eq!(desktop.selected_output_name(), Some("right"));
        assert_eq!(desktop.focused(), Some(moved));
        assert!(desktop.is_visible(moved));
        assert!(desktop.is_visible(same_number_occupant));
        assert!(!desktop.is_visible(occupant));

        assert!(desktop.move_focused_to_output(Direction::Left, OutputMoveWorkspace::KeepNumber));
        assert_eq!(
            desktop.workspace_for_view(moved),
            Some(WorkspaceId::for_output(3, left_id).into())
        );
        assert_eq!(
            desktop.workspace_on_output("left"),
            Some(WorkspaceId::for_output(3, left_id))
        );
        assert_eq!(desktop.focused(), Some(moved));

        assert!(desktop.focus_output(Direction::Right));
        assert!(desktop.switch_workspace(workspace(7)));
        assert!(desktop.focus_output(Direction::Left));
        assert!(desktop.move_focused_to_output(Direction::Right, OutputMoveWorkspace::Visible));
        assert_eq!(
            desktop.workspace_for_view(moved),
            Some(WorkspaceId::for_output(7, right_id).into())
        );
        assert_eq!(desktop.focused(), Some(moved));

        assert!(
            desktop
                .cycle_focused_to_output(CycleDirection::Previous, OutputMoveWorkspace::KeepNumber)
        );
        assert_eq!(
            desktop.workspace_for_view(moved),
            Some(WorkspaceId::for_output(7, left_id).into())
        );
        assert_eq!(
            desktop.workspace_on_output("left"),
            Some(WorkspaceId::for_output(7, left_id))
        );
        assert_eq!(desktop.selected_output_name(), Some("left"));
        assert_eq!(desktop.focused(), Some(moved));
    }

    #[test]
    fn keep_number_refuses_shared_pinned_and_disconnected_destinations() {
        let mut shared = DesktopState::default();
        shared.sync_outputs(vec![output("left", 0), output("right", 800)]);
        let view = shared.create_view(false).expect("view");
        assert!(shared.map_view(view));
        assert!(!shared.move_focused_to_output(Direction::Right, OutputMoveWorkspace::KeepNumber));
        assert_eq!(shared.workspace_for_view(view), Some(workspace(1).into()));

        let mut desktop = DesktopState::default();
        assert!(desktop.replace_workspace_mode(sweets_config::WorkspaceMode::PerMonitor));
        let config = workspace_rules(br#"sweets.workspace(3, { monitor = "left" })"#);
        desktop.set_workspace_rules(config.workspace_rules());
        desktop.sync_outputs(vec![output("left", 0), output("right", 800)]);
        desktop.switch_workspace(workspace(3));
        let view = desktop.create_view(false).expect("view");
        assert!(desktop.map_view(view));
        let origin = desktop.workspace_for_view(view);
        assert!(!desktop.move_focused_to_output(Direction::Right, OutputMoveWorkspace::KeepNumber));
        assert_eq!(desktop.workspace_for_view(view), origin);
        assert_eq!(desktop.selected_output_name(), Some("left"));

        let stale_id = desktop
            .outputs
            .iter()
            .find(|output| output.name == "right")
            .expect("right")
            .id;
        desktop.sync_outputs(vec![output("left", 0)]);
        assert!(!desktop.move_focused_to_output_id(
            stale_id,
            Some(Direction::Right),
            OutputMoveWorkspace::KeepNumber
        ));
        assert_eq!(desktop.workspace_for_view(view), origin);
    }

    #[test]
    fn keep_number_uses_existing_floating_and_covering_move_rules() {
        let mut desktop = DesktopState::default();
        assert!(desktop.replace_workspace_mode(sweets_config::WorkspaceMode::PerMonitor));
        desktop.sync_outputs(vec![output("left", 0), output("right", 800)]);
        assert!(desktop.switch_workspace(workspace(3)));
        let floating = desktop.create_view(true).expect("view");
        assert!(desktop.map_view(floating));
        let before = desktop.target(floating).expect("floating geometry");
        assert!(desktop.move_focused_to_output(Direction::Right, OutputMoveWorkspace::KeepNumber));
        assert!(desktop.is_floating(floating));
        assert_eq!(
            desktop.target(floating),
            Some(LayoutRect::new(
                (before.location.0 + 800, before.location.1),
                before.size,
            ))
        );

        assert!(desktop.set_fullscreen(floating, None, true));
        assert!(desktop.move_focused_to_output(Direction::Left, OutputMoveWorkspace::KeepNumber));
        assert!(!desktop.is_fullscreen(floating));
        assert!(desktop.is_floating(floating));
        assert_eq!(desktop.focused(), Some(floating));
        assert!(desktop.set_maximized(floating, true));
        assert!(desktop.move_focused_to_output(Direction::Right, OutputMoveWorkspace::KeepNumber));
        assert!(!desktop.is_maximized(floating));
        assert!(desktop.is_floating(floating));
    }

    #[test]
    fn keep_number_refuses_special_workspace_origin() {
        let mut desktop = DesktopState::default();
        assert!(desktop.replace_workspace_mode(sweets_config::WorkspaceMode::PerMonitor));
        desktop.sync_outputs(vec![output("left", 0), output("right", 800)]);
        let view = desktop.create_view(false).expect("view");
        assert!(desktop.map_view(view));
        assert!(desktop.move_focused_to_special_workspace(&sweets_config::SpecialName::default()));
        let origin = desktop.workspace_for_view(view);
        assert!(!desktop.move_focused_to_output(Direction::Right, OutputMoveWorkspace::KeepNumber));
        assert_eq!(desktop.workspace_for_view(view), origin);
    }

    #[test]
    fn targeted_output_move_is_source_relative_and_preserves_selection() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            output("left", 0),
            output("middle", 800),
            output("right", 1_600),
        ]);
        let selected_focus = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(selected_focus));

        assert!(desktop.focus_output(Direction::Right));
        let moved = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(moved));
        assert!(desktop.focus_output(Direction::Right));
        let destination_focus = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(destination_focus));

        assert!(desktop.focus_output(Direction::Left));
        assert!(desktop.focus_output(Direction::Left));
        assert_eq!(desktop.focused(), Some(selected_focus));
        assert!(desktop.move_view_to_output(moved, Direction::Right));
        assert_eq!(desktop.selected_output_name(), Some("left"));
        assert_eq!(desktop.focused(), Some(selected_focus));
        assert_eq!(desktop.output_name_for_view(moved), Some("right"));
        assert!(desktop.is_floating(moved));

        assert!(desktop.focus_output(Direction::Right));
        assert!(desktop.focus_output(Direction::Right));
        assert_eq!(desktop.focused(), Some(destination_focus));
    }

    #[test]
    fn targeted_output_id_move_is_exact_and_preserves_destination_state() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            output("left", 0),
            output("middle", 800),
            output("right", 1_600),
        ]);
        let moved = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(moved));

        assert!(desktop.focus_output(Direction::Right));
        assert!(desktop.focus_output(Direction::Right));
        let destination_focus = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(destination_focus));

        assert!(desktop.focus_output(Direction::Left));
        assert!(desktop.focus_output(Direction::Left));
        assert_eq!(desktop.move_view_to_output_name(moved, "right"), Some(true));
        assert_eq!(desktop.selected_output_name(), Some("left"));
        assert_eq!(desktop.output_name_for_view(moved), Some("right"));
        assert!(desktop.is_floating(moved));
        assert_eq!(
            desktop.move_view_to_output_name(moved, "right"),
            Some(false)
        );
        assert_eq!(desktop.move_view_to_output_name(moved, "missing"), None);

        assert!(desktop.focus_output(Direction::Right));
        assert!(desktop.focus_output(Direction::Right));
        assert_eq!(desktop.focused(), Some(destination_focus));
    }

    #[test]
    fn directional_move_uses_local_neighbor_then_cross_monitor_policy() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![output("left", 0), output("right", 800)]);
        let left_stack = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(left_stack));
        let mover = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(mover));
        assert!(desktop.toggle_focused_floating((400, 300)));
        assert_eq!(
            desktop.target(mover),
            Some(LayoutRect::new((200, 150), (400, 300)))
        );
        assert!(desktop.toggle_focused_floating((400, 300)));
        assert!(desktop.focus_output(Direction::Right));
        let right = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(right));
        assert!(desktop.focus(mover));

        let geometry = [left_stack, mover, right]
            .into_iter()
            .filter_map(|id| desktop.target(id).map(|rect| (id, rect)))
            .collect::<Vec<_>>();
        assert!(desktop.move_focused(Direction::Right, &geometry, true));
        assert_eq!(desktop.output_name_for_view(mover), Some("left"));

        let geometry = [left_stack, mover, right]
            .into_iter()
            .filter_map(|id| desktop.target(id).map(|rect| (id, rect)))
            .collect::<Vec<_>>();
        assert!(!desktop.move_focused(Direction::Right, &geometry, false));
        assert_eq!(desktop.output_name_for_view(mover), Some("left"));
        assert!(desktop.move_focused(Direction::Right, &geometry, true));
        assert_eq!(desktop.output_name_for_view(mover), Some("right"));
        assert_eq!(desktop.focused(), Some(mover));
        assert_eq!(desktop.selected_output_name(), Some("right"));
        assert!(
            desktop
                .target(mover)
                .is_some_and(|target| target.location.0 == 800)
        );
        assert!(desktop.toggle_focused_floating((400, 300)));
        assert_eq!(
            desktop.target(mover),
            Some(LayoutRect::new((1_000, 150), (400, 300)))
        );
    }

    #[test]
    fn intersecting_outputs_choose_the_largest_overlap_as_preferred() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![output("left", 0), output("right", 800)]);
        let spanning = LayoutRect::new((700, 100), (500, 200));

        assert_eq!(
            desktop.output_names_intersecting(spanning),
            ["left", "right"]
        );
        assert_eq!(
            desktop.preferred_output_intersecting(spanning).as_deref(),
            Some("right")
        );
        assert_eq!(desktop.output_overlap_area("left", spanning), 20_000);
        assert_eq!(desktop.output_overlap_area("right", spanning), 80_000);
        assert_eq!(desktop.output_overlap_area("missing", spanning), 0);
    }

    #[test]
    fn work_area_retiles_visible_windows_and_restores_full_bounds() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![output("panel-output", 0)]);
        let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(tiled));
        assert!(desktop.map_view(floating));
        let floating_geometry = desktop.target(floating);

        let reserved = LayoutRect::new((0, 40), (800, 560));
        assert!(desktop.set_output_work_areas(&[("panel-output".to_owned(), reserved)]));
        assert_eq!(desktop.target(tiled), Some(reserved));
        assert_eq!(desktop.target(floating), floating_geometry);
        assert!(!desktop.set_output_work_areas(&[("panel-output".to_owned(), reserved)]));

        let full = LayoutRect::new((0, 0), (800, 600));
        assert!(desktop.set_output_work_areas(&[("panel-output".to_owned(), full)]));
        assert_eq!(desktop.target(tiled), Some(full));
        assert_eq!(desktop.target(floating), floating_geometry);
    }

    #[test]
    fn struts_shrink_the_reported_work_area_without_compounding() {
        use crate::layout::LayoutEdges;

        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![output("panel-output", 0)]);
        let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(tiled));

        assert!(desktop.replace_struts(LayoutEdges::new(0, 0, 48, 48)));
        assert_eq!(
            desktop.target(tiled),
            Some(LayoutRect::new((48, 0), (704, 600)))
        );
        assert!(!desktop.replace_struts(LayoutEdges::new(0, 0, 48, 48)));

        let reserved = LayoutRect::new((0, 40), (800, 560));
        assert!(desktop.set_output_work_areas(&[("panel-output".to_owned(), reserved)]));
        assert_eq!(
            desktop.target(tiled),
            Some(LayoutRect::new((48, 40), (704, 560)))
        );
        assert!(!desktop.set_output_work_areas(&[("panel-output".to_owned(), reserved)]));

        desktop.sync_outputs(vec![OutputDescriptor::test(
            "panel-output",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        assert_eq!(
            desktop.target(tiled),
            Some(LayoutRect::new((48, 40), (704, 560)))
        );

        assert!(desktop.replace_struts(LayoutEdges::default()));
        assert_eq!(
            desktop.target(tiled),
            Some(LayoutRect::new((0, 40), (800, 560)))
        );
    }

    #[test]
    fn workspace_pin_survives_disconnect_and_reclaims_reconnected_monitor() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![output("left", 0), output("right", 800)]);
        let view = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));
        let config = workspace_rules(br#"sweets.workspace(1, { monitor = "right" })"#);

        assert!(desktop.replace_workspace_rules(config.workspace_rules()));
        assert_eq!(desktop.output_name_for_view(view), Some("right"));
        assert_eq!(desktop.focused(), Some(view));

        desktop.sync_outputs(vec![output("left", 0)]);
        assert_eq!(desktop.output_name_for_view(view), Some("left"));
        assert_eq!(desktop.focused(), Some(view));

        desktop.sync_outputs(vec![output("right", 800), output("left", 0)]);
        assert_eq!(desktop.output_name_for_view(view), Some("right"));
        assert_eq!(desktop.focused(), Some(view));
        assert_eq!(
            desktop
                .outputs
                .iter()
                .filter_map(|output| output.workspace)
                .collect::<HashSet<_>>()
                .len(),
            2
        );
        assert!(!desktop.replace_workspace_rules(config.workspace_rules()));
    }

    #[test]
    fn workspace_preferences_follow_order_and_reconnect_without_losing_focus() {
        use sweets_config::WorkspaceMode;

        let config = workspace_rules(
            br#"sweets.workspace(1, { monitor = {
            { make = "DEL", serial = "B" }, "left"
        } })"#,
        );
        for mode in [WorkspaceMode::Shared, WorkspaceMode::PerMonitor] {
            let mut desktop = DesktopState::default();
            desktop.replace_workspace_mode(mode);
            desktop.sync_outputs(vec![
                identified_output("left", 0, "A"),
                identified_output("right", 800, "B"),
            ]);
            assert!(desktop.select_output_named("right"));
            let occupant = desktop.create_view(false).expect("destination workspace");
            assert!(desktop.map_view(occupant));
            assert!(desktop.select_output_named("left"));
            let view = desktop.create_view(false).expect("workspace has room");
            assert!(desktop.map_view(view));
            assert!(desktop.replace_workspace_rules(config.workspace_rules()));
            assert_eq!(desktop.output_name_for_view(view), Some("right"));
            assert_eq!(desktop.focused(), Some(view));

            for (outputs, expected) in [
                (vec![identified_output("left", 0, "A")], "left"),
                (vec![identified_output("survivor", 0, "C")], "survivor"),
                (
                    vec![
                        identified_output("survivor", 0, "C"),
                        identified_output("left", 800, "A"),
                    ],
                    "left",
                ),
                (
                    vec![
                        identified_output("left", 0, "A"),
                        identified_output("renamed", 800, "B"),
                    ],
                    "renamed",
                ),
            ] {
                desktop.sync_outputs(outputs);
                assert_eq!(
                    desktop.output_name_for_view(view),
                    Some(expected),
                    "{mode:?}"
                );
                assert_eq!(desktop.focused(), Some(view), "{mode:?}");
                let owner = desktop
                    .outputs
                    .iter()
                    .find(|output| output.name == expected)
                    .expect("owner");
                assert_eq!(owner.workspace.map(WorkspaceId::number), Some(1));
                let visible = desktop
                    .outputs
                    .iter()
                    .filter_map(|output| output.workspace)
                    .collect::<Vec<_>>();
                assert_eq!(
                    visible.iter().copied().collect::<HashSet<_>>().len(),
                    visible.len()
                );
                let request = desktop
                    .resolve_workspace_request(WorkspaceId::from_number(1).expect("number"), None)
                    .expect("request resolves");
                assert_eq!(
                    desktop.output_id_for_workspace(request.into()),
                    Some(owner.id)
                );
            }
            assert!(!desktop.replace_workspace_rules(config.workspace_rules()));
        }
    }

    #[test]
    fn description_pin_follows_a_panel_across_connectors_and_disconnect() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            identified_output("DP-1", 0, "A"),
            identified_output("DP-2", 800, "B"),
        ]);
        let view = desktop.create_view(false).expect("workspace has room");
        assert!(desktop.map_view(view));
        let config = workspace_rules(
            br#"sweets.workspace(1, { monitor = { make = "DEL", serial = "B" } })"#,
        );
        assert!(desktop.replace_workspace_rules(config.workspace_rules()));
        assert_eq!(desktop.output_name_for_view(view), Some("DP-2"));

        desktop.sync_outputs(vec![identified_output("DP-1", 0, "A")]);
        assert_eq!(desktop.output_name_for_view(view), Some("DP-1"));

        desktop.sync_outputs(vec![
            identified_output("DP-1", 0, "B"),
            identified_output("DP-2", 800, "A"),
        ]);
        assert_eq!(desktop.output_name_for_view(view), Some("DP-1"));
    }

    #[test]
    fn named_focus_resolves_live_identity_after_reorder_removal_and_reconnection() {
        use sweets_config::{MonitorDescription, MonitorSelector, WorkspaceMode};

        let description = MonitorSelector::Description(
            MonitorDescription::new(Some("DEL".to_owned()), None, None).expect("valid identity"),
        );
        let connector = MonitorSelector::Connector("DP-2".to_owned());
        for mode in [WorkspaceMode::Shared, WorkspaceMode::PerMonitor] {
            let mut desktop = DesktopState::default();
            desktop.replace_workspace_mode(mode);
            desktop.sync_outputs(vec![
                identified_output("DP-2", 800, "B"),
                identified_output("DP-1", 0, "A"),
            ]);
            assert_eq!(desktop.output_matching(&description), Some("DP-1"));
            desktop.focus_output_named("DP-1");
            let left = desktop.create_view(false).expect("room");
            assert!(desktop.map_view(left));
            assert!(desktop.focus_output_named("DP-2"));
            let right = desktop.create_view(false).expect("room");
            assert!(desktop.map_view(right));
            let memberships = [
                desktop.workspace_for_view(left),
                desktop.workspace_for_view(right),
            ];
            assert!(desktop.focus_output_named("DP-1"));
            assert_eq!(desktop.focused(), Some(left));
            assert!(!desktop.focus_output_named("missing"));
            assert_eq!(desktop.focused(), Some(left));
            desktop.sync_outputs(vec![
                identified_output("DP-1", 0, "A"),
                identified_output("DP-2", 800, "B"),
            ]);
            assert_eq!(desktop.output_matching(&description), Some("DP-1"));
            let resolved = desktop
                .output_matching(&connector)
                .expect("connected")
                .to_owned();
            assert!(desktop.focus_output_named(&resolved));
            assert_eq!(desktop.focused(), Some(right));
            assert_eq!(
                [
                    desktop.workspace_for_view(left),
                    desktop.workspace_for_view(right)
                ],
                memberships
            );
            desktop.sync_outputs(vec![identified_output("DP-1", 0, "A")]);
            assert_eq!(desktop.output_matching(&connector), None);
            desktop.sync_outputs(vec![
                identified_output("DP-2", 800, "B"),
                identified_output("DP-1", 0, "A"),
            ]);
            assert_eq!(desktop.output_matching(&connector), Some("DP-2"));
            assert_eq!(desktop.output_matching(&description), Some("DP-1"));
            let panel = MonitorSelector::Description(
                MonitorDescription::new(None, None, Some("B".to_owned())).expect("valid identity"),
            );
            assert_eq!(desktop.output_matching(&panel), Some("DP-2"));
            desktop.sync_outputs(vec![
                identified_output("DP-1", 0, "B"),
                identified_output("DP-2", 800, "A"),
            ]);
            assert_eq!(desktop.output_matching(&panel), Some("DP-1"));
        }
    }

    #[test]
    fn ambiguous_description_pin_chooses_the_first_connector_name() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            identified_output("DP-2", 800, "B"),
            identified_output("DP-1", 0, "A"),
        ]);
        let view = desktop
            .create_view_on_workspace(false, workspace(1))
            .expect("workspace has room");
        assert!(desktop.map_view(view));
        let config = workspace_rules(br#"sweets.workspace(1, { monitor = { make = "DEL" } })"#);
        assert!(desktop.replace_workspace_rules(config.workspace_rules()));
        assert_eq!(desktop.output_name_for_view(view), Some("DP-1"));
    }
}
