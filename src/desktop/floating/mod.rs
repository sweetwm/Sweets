mod edge;
pub(super) mod geometry;
mod preset;

pub(crate) use preset::FloatingPresetError;

use super::{
    DesktopState, Direction, ResizeAxis, ResizeDirection, ViewId, ViewLifecycle, ViewMode,
    snap::SnapEdges,
};
use crate::layout::LayoutRect;

const DEFAULT_SIZE: (i32, i32) = (640, 480);
const MINIMUM_SIZE: (i32, i32) = (64, 48);
const RECOVERABLE_EDGE: i32 = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FloatingMove {
    Step,
    Edge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GrabKind {
    Move,
    Resize(ResizeEdge),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AspectRatio {
    content: (i32, i32),
    border: i32,
}

impl AspectRatio {
    pub(crate) fn from_outer(outer: (i32, i32), border: i32) -> Option<Self> {
        let content = (
            outer.0.saturating_sub(border),
            outer.1.saturating_sub(border),
        );
        (content.0 > 0 && content.1 > 0).then_some(Self { content, border })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ResizeEdge {
    pub(crate) left: bool,
    pub(crate) right: bool,
    pub(crate) top: bool,
    pub(crate) bottom: bool,
}

impl ResizeEdge {
    pub(crate) fn new(left: bool, right: bool, top: bool, bottom: bool) -> Self {
        Self {
            left,
            right,
            top,
            bottom,
        }
    }

    pub(crate) fn from_quadrant(geometry: LayoutRect, pointer: (f64, f64)) -> Self {
        let center_x = f64::from(geometry.location.0) + f64::from(geometry.size.0) / 2.0;
        let center_y = f64::from(geometry.location.1) + f64::from(geometry.size.1) / 2.0;
        Self {
            left: pointer.0 < center_x,
            right: pointer.0 >= center_x,
            top: pointer.1 < center_y,
            bottom: pointer.1 >= center_y,
        }
    }

    pub(crate) fn is_valid(self) -> bool {
        !(self.left && self.right)
            && !(self.top && self.bottom)
            && (self.left || self.right || self.top || self.bottom)
    }
}

impl DesktopState {
    pub(crate) fn set_dialog_floating(&mut self, id: ViewId) -> bool {
        if self.is_covering(id) {
            return false;
        }
        let Some(view) = self.views.iter().find(|view| view.id == id) else {
            return false;
        };
        if view.mode == ViewMode::Floating {
            return false;
        }
        let geometry = view.target.or_else(|| {
            self.bounds_for_view(id)
                .map(|bounds| self.initial_floating_geometry(id, bounds))
        });
        self.set_floating(id, geometry)
    }

    pub(crate) fn toggle_focused_floating(&mut self, preferred_size: (i32, i32)) -> bool {
        let Some(id) = self.focused() else {
            return false;
        };
        self.set_view_floating(id, !self.is_floating(id), preferred_size)
    }

    /// gives every eligible view on the selected workspace one floating state
    pub(crate) fn toggle_all_floating(
        &mut self,
        preferred_sizes: &[(ViewId, (i32, i32))],
    ) -> Option<(bool, usize)> {
        let workspace = self.selected_workspace_id()?;
        let mut eligible = Vec::new();
        for view in self.views.iter().filter(|view| {
            view.workspace == workspace
                && view.lifecycle == ViewLifecycle::Mapped
                && view.closing.is_none()
                && !view.minimized
        }) {
            if self.is_covering(view.id) {
                tracing::debug!(id = ?view.id, "toggle all floating skipped a covering window");
            } else if self.is_pinned(view.id) {
                tracing::debug!(id = ?view.id, "toggle all floating skipped a pinned window");
            } else {
                eligible.push(view.id);
            }
        }
        if eligible.is_empty() {
            return None;
        }
        let floating = eligible.iter().any(|id| !self.is_floating(*id));
        let mut changed = 0;
        for id in eligible {
            let preferred_size = preferred_sizes
                .iter()
                .find_map(|(candidate, size)| (*candidate == id).then_some(*size))
                .unwrap_or(DEFAULT_SIZE);
            changed += usize::from(self.set_view_floating(id, floating, preferred_size));
        }
        if !floating && let Some(id) = self.focused() {
            self.reveal_view(id);
        }
        Some((floating, changed))
    }

    pub(crate) fn set_view_floating(
        &mut self,
        id: ViewId,
        floating: bool,
        preferred_size: (i32, i32),
    ) -> bool {
        if self.is_scratchpad(id) && !floating {
            tracing::debug!(?id, "release a scratchpad before tiling it");
            return false;
        }
        if !self.is_mapped(id) {
            return false;
        }
        if self.is_covering(id) {
            return false;
        }
        let Some(view) = self.views.iter().find(|view| view.id == id) else {
            return false;
        };
        let currently_floating = view.mode == ViewMode::Floating;
        if currently_floating == floating {
            return false;
        }
        if !floating {
            let workspace_id = view.workspace;
            let group = self.remembered_group(id, workspace_id);
            let index = self.take_remembered_slot(id, workspace_id).unwrap_or(0);
            let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
                return false;
            };
            view.floating_geometry = view.target;
            view.mode = ViewMode::Tiled;
            view.group = group;
            // a pin carries one floating rectangle; a tiled view has a slot in
            // each workspace's layout instead, so tiling drops the pin
            if view.pin.take().is_some() {
                tracing::debug!(?id, "pin cleared: the view is tiled again");
            }
            if let Some(workspace) = self.workspace_mut(workspace_id) {
                workspace.floating_stack.retain(|view| *view != id);
                let index = index.min(workspace.tiled_order.len());
                workspace.tiled_order.insert(index, id);
            }
            self.retile_workspace(workspace_id);
            if self.focused() == Some(id) {
                self.reveal_view(id);
            }
            return true;
        }

        let geometry = view.floating_geometry.or_else(|| {
            self.bounds_for_view(id)
                .map(|bounds| centered_geometry(bounds, preferred_size))
        });
        self.set_floating(id, geometry)
    }

    /// centers the focused floating window in its work area at its own size
    pub(crate) fn center_focused_floating(&mut self) -> bool {
        let Some((index, target, bounds)) = self.focused_floating_target() else {
            return false;
        };
        let geometry = clamp_recoverable(
            LayoutRect::new(centered_location(bounds, target.size), target.size),
            bounds,
        );
        self.commit_floating_geometry(index, target, geometry)
    }

    /// moves the focused floating window one configured step in `direction`
    pub(crate) fn move_focused_floating(&mut self, direction: Direction) -> bool {
        let Some((index, target, bounds)) = self.focused_floating_target() else {
            tracing::debug!(
                ?direction,
                "floating step move refused an ineligible window"
            );
            return false;
        };
        let step = i32::from(self.floating_step);
        let delta = match direction {
            Direction::Left => (-step, 0),
            Direction::Right => (step, 0),
            Direction::Up => (0, -step),
            Direction::Down => (0, step),
        };
        let moved = LayoutRect::new(
            (
                target.location.0.saturating_add(delta.0),
                target.location.1.saturating_add(delta.1),
            ),
            target.size,
        );
        self.commit_floating_geometry(index, target, clamp_recoverable(moved, bounds))
    }

    /// resizes the focused floating window one configured step along `axis`
    pub(crate) fn resize_focused_floating(
        &mut self,
        axis: ResizeAxis,
        direction: ResizeDirection,
    ) -> bool {
        let Some((index, target, bounds)) = self.focused_floating_target() else {
            tracing::debug!(
                ?axis,
                ?direction,
                "floating resize refused an ineligible window"
            );
            return false;
        };
        let id = self.views[index].id;
        let step = match direction {
            ResizeDirection::Grow => i32::from(self.floating_step),
            ResizeDirection::Shrink => -i32::from(self.floating_step),
        };
        let size = match axis {
            ResizeAxis::Horizontal => (
                target.size.0.saturating_add(step).max(MINIMUM_SIZE.0),
                target.size.1,
            ),
            ResizeAxis::Vertical => (
                target.size.0,
                target.size.1.saturating_add(step).max(MINIMUM_SIZE.1),
            ),
        };
        let size = if self.keep_aspect_ratio(id) {
            let border = self.border_width(id).saturating_mul(2);
            AspectRatio::from_outer(target.size, border)
                .map_or(size, |aspect| aspect_size(aspect, size, axis))
        } else {
            size
        };
        // the top-left corner anchors the resize, so only the right and bottom
        // edges travel and a repeated keypress keeps growing the same way
        let geometry = self.constrain_floating_geometry(
            id,
            LayoutRect::new(target.location, size),
            ResizeEdge::new(false, true, false, true),
        );
        self.commit_floating_geometry(index, target, clamp_recoverable(geometry, bounds))
    }

    fn focused_floating_target(&self) -> Option<(usize, LayoutRect, LayoutRect)> {
        self.floating_target(self.focused()?)
    }

    fn floating_target(&self, id: ViewId) -> Option<(usize, LayoutRect, LayoutRect)> {
        if !self.is_visible(id)
            || !self.is_floating(id)
            || self.is_covering(id)
            || self.move_overlay() == Some(id)
        {
            return None;
        }
        let index = self
            .views
            .iter()
            .position(|view| view.id == id && view.closing.is_none())?;
        let bounds = self.bounds_for_view(id)?;
        let target = self.views[index].target?;
        Some((index, target, bounds))
    }

    fn commit_floating_geometry(
        &mut self,
        index: usize,
        target: LayoutRect,
        geometry: LayoutRect,
    ) -> bool {
        if target == geometry {
            return false;
        }
        let view = &mut self.views[index];
        view.target = Some(geometry);
        view.floating_geometry = Some(geometry);
        true
    }

    pub(crate) fn begin_floating_grab(&mut self, id: ViewId) -> Option<LayoutRect> {
        if !self.is_focusable(id) || self.is_covering(id) {
            return None;
        }
        if !self.is_floating(id) {
            let geometry = self.target(id)?;
            self.set_floating(id, Some(geometry));
        }
        self.focus(id);
        self.remember_scratchpad_grab_origin(id);
        self.begin_floating_snap(id);
        self.target(id)
    }

    pub(crate) fn keep_aspect_ratio(&self, id: ViewId) -> bool {
        self.view(id).is_some_and(|view| view.keep_aspect_ratio)
    }

    pub(crate) fn update_floating_grab(
        &mut self,
        id: ViewId,
        origin: LayoutRect,
        kind: GrabKind,
        aspect: Option<AspectRatio>,
        delta: (i32, i32),
        pointer: impl Into<super::MovePoint>,
    ) -> bool {
        let pointer = pointer.into();
        if !self.is_focusable(id) || !self.is_floating(id) || self.is_covering(id) {
            return false;
        }
        // content ratio stays fixed for the grab, a live border-style
        // change still uses the current decoration width for outer geometry
        let aspect = aspect.map(|mut ratio| {
            ratio.border = self.border_width(id).saturating_mul(2);
            ratio
        });
        // a move belongs to whichever output the pointer is over; a resize
        // cannot change output, so it keeps the view's own
        let output = match kind {
            GrabKind::Move => self.move_destination(pointer).map(|(output, _, _)| output),
            GrabKind::Resize(_) => None,
        };
        let bounds = match kind {
            GrabKind::Move => self
                .move_destination(pointer)
                .map(|(_, _, work_area)| work_area)
                .or_else(|| self.bounds_for_view(id)),
            GrabKind::Resize(_) => self.bounds_for_view(id),
        };
        let Some(bounds) = bounds else {
            return false;
        };
        let geometry = match kind {
            GrabKind::Move => LayoutRect::new(
                (
                    origin.location.0.saturating_add(delta.0),
                    origin.location.1.saturating_add(delta.1),
                ),
                origin.size,
            ),
            GrabKind::Resize(edges) => resized_geometry(origin, edges, delta),
        };
        // snapping transforms the rectangle the pointer asked for, before
        // anything downstream sees it, so a snapped grab is indistinguishable
        // from a freehand one that happened to land on the same coordinate
        let output = output.or_else(|| self.output_for_view(id));
        let driver = match (kind, aspect) {
            (GrabKind::Resize(edges), Some(ratio)) => Some(aspect_driver(edges, delta, ratio)),
            _ => None,
        };
        let snap = match driver {
            Some(ResizeAxis::Horizontal) => (snap_edges(kind).0, SnapEdges::Fixed),
            Some(ResizeAxis::Vertical) => (SnapEdges::Fixed, snap_edges(kind).1),
            None => snap_edges(kind),
        };
        let geometry =
            self.snap_floating_geometry(id, geometry, snap, output, pointer.projected_workspace());
        let geometry = match (kind, aspect, driver) {
            (GrabKind::Resize(edges), Some(ratio), Some(driver)) => {
                aspect_geometry(origin, geometry, edges, ratio, driver)
            }
            _ => geometry,
        };
        let geometry = match kind {
            GrabKind::Move => geometry,
            GrabKind::Resize(edges) => {
                let constrained = self.constrain_floating_geometry(id, geometry, edges);
                if aspect.is_some() {
                    center_unpulled_axes(geometry, constrained, edges)
                } else {
                    constrained
                }
            }
        };
        let geometry = clamp_recoverable(geometry, bounds);
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.target == Some(geometry) {
            return false;
        }
        view.target = Some(geometry);
        view.floating_geometry = Some(geometry);
        true
    }

    pub(crate) fn set_initial_floating_size(&mut self, id: ViewId, size: (i32, i32)) -> bool {
        let Some(bounds) = self.bounds_for_view(id) else {
            return false;
        };
        let border = self.border_width(id).saturating_mul(2);
        let content = self.effective_size_hints(id).constrain(size);
        let geometry = centered_geometry(
            bounds,
            (
                content.0.saturating_add(border),
                content.1.saturating_add(border),
            ),
        );
        self.set_floating(id, Some(geometry))
    }

    /// the centered opening rectangle for a floating view, already reduced to
    /// what its effective size hints allow
    pub(super) fn initial_floating_geometry(&self, id: ViewId, bounds: LayoutRect) -> LayoutRect {
        let border = self.border_width(id).saturating_mul(2);
        let content = self.effective_size_hints(id).constrain((
            DEFAULT_SIZE.0.saturating_sub(border),
            DEFAULT_SIZE.1.saturating_sub(border),
        ));
        centered_geometry(
            bounds,
            (
                content.0.saturating_add(border),
                content.1.saturating_add(border),
            ),
        )
    }

    /// `geometry` reduced to what this view's effective size hints allow
    pub(super) fn bounded_floating_geometry(&self, id: ViewId, geometry: LayoutRect) -> LayoutRect {
        self.constrain_floating_geometry(id, geometry, ResizeEdge::new(false, true, false, true))
    }

    fn constrain_floating_geometry(
        &self,
        id: ViewId,
        geometry: LayoutRect,
        edges: ResizeEdge,
    ) -> LayoutRect {
        let border = self.border_width(id).saturating_mul(2);
        let content = self.effective_size_hints(id).constrain((
            geometry.size.0.saturating_sub(border),
            geometry.size.1.saturating_sub(border),
        ));
        let size = (
            content.0.saturating_add(border),
            content.1.saturating_add(border),
        );
        let location = (
            if edges.left {
                geometry.location.0.saturating_add(geometry.size.0 - size.0)
            } else {
                geometry.location.0
            },
            if edges.top {
                geometry.location.1.saturating_add(geometry.size.1 - size.1)
            } else {
                geometry.location.1
            },
        );
        LayoutRect::new(location, size)
    }

    pub(crate) fn finish_floating_move(
        &mut self,
        id: ViewId,
        point: impl Into<super::MovePoint>,
    ) -> bool {
        let point = point.into();
        self.clear_move_overlay(id);
        if !self.is_focusable(id) || !self.is_floating(id) || self.is_covering(id) {
            return false;
        }
        let Some((output, workspace, _)) = self.move_destination(point) else {
            return false;
        };
        if let Some(changed) = self.move_scratchpad_to_output(id, workspace, true, true) {
            return changed;
        }
        let changed = self.move_view_between_workspaces_at(
            id,
            workspace.into(),
            Some(super::workspace::WorkspaceOutput::Follow(output)),
            super::workspace::TiledEntry::Default,
            super::workspace::FloatingMigration::Preserve,
        );
        if !changed {
            self.retile_workspace(workspace.into());
        }
        changed
    }

    pub(crate) fn cancel_floating_move(&mut self, id: ViewId, origin: LayoutRect) -> bool {
        self.clear_move_overlay(id);
        if !self.is_focusable(id) || !self.is_floating(id) || self.is_covering(id) {
            return false;
        }
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.target == Some(origin) {
            return false;
        }
        view.target = Some(origin);
        view.floating_geometry = Some(origin);
        true
    }

    pub(crate) fn sync_floating_committed_size(&mut self, id: ViewId, size: (i32, i32)) -> bool {
        // a move target is global transient geometry; ownership and its
        // recovery bounds remain on the source output until release
        let move_owns_geometry = self.move_overlay() == Some(id);
        if size.0 <= 0
            || size.1 <= 0
            || !self.is_floating(id)
            || self.is_covering(id)
            || self.is_minimized(id)
            || self.hidden_scratchpad_contains(id)
            || move_owns_geometry
        {
            return false;
        }
        let Some(bounds) = self.bounds_for_view(id) else {
            return false;
        };
        let border = self.border_width(id);
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        let Some(target) = view.target else {
            return false;
        };
        let outer_size = (
            size.0.saturating_add(border.saturating_mul(2)),
            size.1.saturating_add(border.saturating_mul(2)),
        );
        let geometry = clamp_recoverable(LayoutRect::new(target.location, outer_size), bounds);
        if target == geometry {
            return false;
        }
        view.target = Some(geometry);
        view.floating_geometry = Some(geometry);
        true
    }

    pub(in crate::desktop) fn set_floating(
        &mut self,
        id: ViewId,
        geometry: Option<LayoutRect>,
    ) -> bool {
        self.clear_tiled_move_visual(id);
        let Some(index) = self.views.iter().position(|view| view.id == id) else {
            return false;
        };
        let workspace_id = self.views[index].workspace;
        let bounds = self.bounds_for_view(id);
        let geometry = geometry
            .map(|geometry| self.bounded_floating_geometry(id, geometry))
            .or_else(|| bounds.map(|bounds| self.initial_floating_geometry(id, bounds)));
        self.remember_slot(id);
        let newly_floating = self.views[index].mode != ViewMode::Floating;
        let view = &mut self.views[index];
        view.mode = ViewMode::Floating;
        view.group = None;
        view.floating_geometry = geometry;
        let mapped = view.lifecycle == ViewLifecycle::Mapped;
        if mapped {
            view.target = view.floating_geometry;
        }
        if mapped && let Some(workspace) = self.workspace_mut(workspace_id) {
            workspace.tiled_order.retain(|view| *view != id);
            workspace.floating_stack.retain(|view| *view != id);
            workspace.floating_stack.push(id);
        }
        if newly_floating && mapped {
            self.mark_floating_raised(id);
        }
        self.retile_workspace(workspace_id);
        true
    }
}

pub(super) fn initial_geometry(bounds: LayoutRect) -> LayoutRect {
    centered_geometry(bounds, DEFAULT_SIZE)
}

pub(super) fn centered_geometry(bounds: LayoutRect, preferred_size: (i32, i32)) -> LayoutRect {
    let width = preferred_size
        .0
        .max(MINIMUM_SIZE.0.min(bounds.size.0))
        .min(bounds.size.0.max(1));
    let height = preferred_size
        .1
        .max(MINIMUM_SIZE.1.min(bounds.size.1))
        .min(bounds.size.1.max(1));
    LayoutRect::new(centered_location(bounds, (width, height)), (width, height))
}

/// the location that centers `size` in `bounds`
fn centered_location(bounds: LayoutRect, size: (i32, i32)) -> (i32, i32) {
    (
        bounds
            .location
            .0
            .saturating_add(bounds.size.0.saturating_sub(size.0) / 2),
        bounds
            .location
            .1
            .saturating_add(bounds.size.1.saturating_sub(size.1) / 2),
    )
}

fn resized_geometry(origin: LayoutRect, edges: ResizeEdge, delta: (i32, i32)) -> LayoutRect {
    let mut location = origin.location;
    let mut size = origin.size;
    if edges.left {
        let width = origin.size.0.saturating_sub(delta.0).max(MINIMUM_SIZE.0);
        location.0 = origin
            .location
            .0
            .saturating_add(origin.size.0.saturating_sub(width));
        size.0 = width;
    } else if edges.right {
        size.0 = origin.size.0.saturating_add(delta.0).max(MINIMUM_SIZE.0);
    }
    if edges.top {
        let height = origin.size.1.saturating_sub(delta.1).max(MINIMUM_SIZE.1);
        location.1 = origin
            .location
            .1
            .saturating_add(origin.size.1.saturating_sub(height));
        size.1 = height;
    } else if edges.bottom {
        size.1 = origin.size.1.saturating_add(delta.1).max(MINIMUM_SIZE.1);
    }
    LayoutRect::new(location, size)
}

fn aspect_size(aspect: AspectRatio, requested: (i32, i32), driver: ResizeAxis) -> (i32, i32) {
    let (width, height) = aspect.content;
    let border = aspect.border;
    match driver {
        ResizeAxis::Horizontal => (
            requested.0,
            scaled_dimension(requested.0.saturating_sub(border).max(1), height, width)
                .saturating_add(border),
        ),
        ResizeAxis::Vertical => (
            scaled_dimension(requested.1.saturating_sub(border).max(1), width, height)
                .saturating_add(border),
            requested.1,
        ),
    }
}

fn scaled_dimension(value: i32, numerator: i32, denominator: i32) -> i32 {
    let scaled = (i64::from(value) * i64::from(numerator) + i64::from(denominator) / 2)
        / i64::from(denominator);
    scaled.clamp(1, i64::from(i32::MAX)) as i32
}

fn aspect_driver(edges: ResizeEdge, delta: (i32, i32), aspect: AspectRatio) -> ResizeAxis {
    if !edges.left && !edges.right {
        return ResizeAxis::Vertical;
    }
    if !edges.top && !edges.bottom {
        return ResizeAxis::Horizontal;
    }
    if i64::from(delta.0).abs() * i64::from(aspect.content.1)
        >= i64::from(delta.1).abs() * i64::from(aspect.content.0)
    {
        ResizeAxis::Horizontal
    } else {
        ResizeAxis::Vertical
    }
}

fn aspect_geometry(
    origin: LayoutRect,
    requested: LayoutRect,
    edges: ResizeEdge,
    aspect: AspectRatio,
    driver: ResizeAxis,
) -> LayoutRect {
    let size = aspect_size(aspect, requested.size, driver);
    let x = if edges.left {
        origin
            .location
            .0
            .saturating_add(origin.size.0.saturating_sub(size.0))
    } else if edges.right {
        origin.location.0
    } else {
        origin
            .location
            .0
            .saturating_add((origin.size.0 - size.0) / 2)
    };
    let y = if edges.top {
        origin
            .location
            .1
            .saturating_add(origin.size.1.saturating_sub(size.1))
    } else if edges.bottom {
        origin.location.1
    } else {
        origin
            .location
            .1
            .saturating_add((origin.size.1 - size.1) / 2)
    };
    LayoutRect::new((x, y), size)
}

fn center_unpulled_axes(
    requested: LayoutRect,
    constrained: LayoutRect,
    edges: ResizeEdge,
) -> LayoutRect {
    LayoutRect::new(
        (
            if !edges.left && !edges.right {
                constrained
                    .location
                    .0
                    .saturating_add((requested.size.0 - constrained.size.0) / 2)
            } else {
                constrained.location.0
            },
            if !edges.top && !edges.bottom {
                constrained
                    .location
                    .1
                    .saturating_add((requested.size.1 - constrained.size.1) / 2)
            } else {
                constrained.location.1
            },
        ),
        constrained.size,
    )
}

/// which edge of each axis this grab is allowed to snap
fn snap_edges(kind: GrabKind) -> (SnapEdges, SnapEdges) {
    let GrabKind::Resize(edges) = kind else {
        return (SnapEdges::Both, SnapEdges::Both);
    };
    (
        axis_snap_edges(edges.left, edges.right),
        axis_snap_edges(edges.top, edges.bottom),
    )
}

fn axis_snap_edges(near: bool, far: bool) -> SnapEdges {
    match (near, far) {
        (true, false) => SnapEdges::Near,
        (false, true) => SnapEdges::Far,
        _ => SnapEdges::Fixed,
    }
}

impl super::ViewRecord {
    /// rebases a live or saved rectangle during a workspace transfer
    pub(super) fn relocate_floating_geometry(&mut self, from: LayoutRect, to: LayoutRect) {
        // A pin keeps its rectangle in the anchor output's coordinate space.
        if self.pin.is_none()
            && let Some(geometry) = self.floating_geometry
        {
            self.floating_geometry = Some(translate_recoverable(geometry, from, to));
        }
    }
}

/// carries a floating rectangle from one area to another at the same offset
pub(super) fn translate_recoverable(
    geometry: LayoutRect,
    from: LayoutRect,
    to: LayoutRect,
) -> LayoutRect {
    let location = (
        to.location
            .0
            .saturating_add(geometry.location.0.saturating_sub(from.location.0)),
        to.location
            .1
            .saturating_add(geometry.location.1.saturating_sub(from.location.1)),
    );
    clamp_recoverable(LayoutRect::new(location, geometry.size), to)
}

pub(super) fn clamp_recoverable(geometry: LayoutRect, bounds: LayoutRect) -> LayoutRect {
    let visible_x = RECOVERABLE_EDGE.min(geometry.size.0.max(1));
    let visible_y = RECOVERABLE_EDGE.min(geometry.size.1.max(1));
    let minimum_x = bounds
        .location
        .0
        .saturating_sub(geometry.size.0)
        .saturating_add(visible_x);
    let maximum_x = bounds
        .location
        .0
        .saturating_add(bounds.size.0)
        .saturating_sub(visible_x);
    let minimum_y = bounds
        .location
        .1
        .saturating_sub(geometry.size.1)
        .saturating_add(visible_y);
    let maximum_y = bounds
        .location
        .1
        .saturating_add(bounds.size.1)
        .saturating_sub(visible_y);
    LayoutRect::new(
        (
            geometry.location.0.clamp(minimum_x, maximum_x),
            geometry.location.1.clamp(minimum_y, maximum_y),
        ),
        geometry.size,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        AspectRatio, Direction, GrabKind, ResizeAxis, ResizeDirection, ResizeEdge, aspect_driver,
        aspect_geometry, resized_geometry,
    };
    use crate::{
        desktop::{CycleDirection, DEFAULT_WORKSPACE, DesktopState, ViewId, WorkspaceId},
        layout::LayoutRect,
    };

    fn workspace(number: u8) -> WorkspaceId {
        WorkspaceId::from_number(number).unwrap_or(DEFAULT_WORKSPACE)
    }

    #[test]
    fn aspect_resize_keeps_anchors_for_each_edge_and_corner() {
        let origin = LayoutRect::new((100, 100), (400, 300));
        let aspect = AspectRatio::from_outer(origin.size, 0).expect("positive content size");
        let cases = [
            (
                ResizeEdge::new(false, true, false, false),
                (120, 0),
                LayoutRect::new((100, 55), (520, 390)),
            ),
            (
                ResizeEdge::new(true, false, false, false),
                (120, 0),
                LayoutRect::new((220, 145), (280, 210)),
            ),
            (
                ResizeEdge::new(false, false, true, false),
                (0, 60),
                LayoutRect::new((140, 160), (320, 240)),
            ),
            (
                ResizeEdge::new(false, false, false, true),
                (0, 60),
                LayoutRect::new((60, 100), (480, 360)),
            ),
            (
                ResizeEdge::new(true, false, true, false),
                (80, 30),
                LayoutRect::new((180, 160), (320, 240)),
            ),
            (
                ResizeEdge::new(false, true, false, true),
                (40, 90),
                LayoutRect::new((100, 100), (520, 390)),
            ),
        ];
        for (edges, delta, expected) in cases {
            let requested = resized_geometry(origin, edges, delta);
            let driver = aspect_driver(edges, delta, aspect);
            assert_eq!(
                aspect_geometry(origin, requested, edges, aspect, driver),
                expected
            );
        }
    }

    #[test]
    fn an_opening_rule_keeps_keyboard_resize_ratio_until_size_hints_win() {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/floating.lua"),
            br#"sweets.window_rule({ app_id = "video", floating = true, keep_aspect_ratio = true, max_size = { 660, 490 } })"#,
        ).expect("aspect rule should load");
        let policy = config
            .resolve_opening_policy(&sweets_config::ViewIdentity::xdg(
                Some("video".to_owned()),
                None,
                false,
                false,
            ))
            .expect("aspect rule should resolve");
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let view = desktop.create_view(true).expect("output has a workspace");
        desktop.apply_opening_policy(view, &policy, true, None);
        assert!(desktop.map_view(view));
        assert!(desktop.resize_focused_floating(ResizeAxis::Horizontal, ResizeDirection::Grow));
        // requested 690x517 is bounded to 664x494 by the rule's content limit
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((180, 160), (664, 494)))
        );
    }

    #[test]
    fn a_corner_snap_moves_only_the_aspect_driving_edge() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        desktop.replace_snap(sweets_config::SnapConfig::new(true, 100, 0, false));
        let view = desktop.create_view(true).expect("output has a workspace");
        assert!(desktop.map_view(view));
        let origin = desktop
            .begin_floating_grab(view)
            .expect("floating view is grabbable");
        let border = desktop.border_width(view).saturating_mul(2);
        let aspect = AspectRatio::from_outer(origin.size, border).expect("positive content size");
        assert!(desktop.update_floating_grab(
            view,
            origin,
            GrabKind::Resize(ResizeEdge::new(false, true, false, true)),
            Some(aspect),
            (170, 100),
            (990.0, 740.0),
        ));
        // right edge snaps to 1000, the bottom edge stays at 775, following
        // the captured content ratio rather than snapping independently to 800
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((180, 160), (820, 615)))
        );
    }

    #[test]
    fn floating_toggle_preserves_geometry_focus_and_layering() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        let floating = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(tiled));
        assert!(desktop.map_view(floating));

        assert!(desktop.toggle_focused_floating((400, 300)));
        assert_eq!(desktop.focused(), Some(floating));
        assert_eq!(
            desktop.target(floating),
            Some(LayoutRect::new((300, 250), (400, 300)))
        );
        assert_eq!(
            desktop.target(tiled),
            Some(LayoutRect::new((0, 0), (1000, 800)))
        );
        assert!(desktop.focus(tiled));
        assert_eq!(
            desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
            vec![floating, tiled]
        );
        assert!(desktop.cycle_focus_excluding(CycleDirection::Next, &[]));
        assert_eq!(desktop.focused(), Some(floating));

        let origin = desktop
            .target(floating)
            .unwrap_or(LayoutRect::new((0, 0), (1, 1)));
        assert!(desktop.update_floating_grab(
            floating,
            origin,
            GrabKind::Move,
            None,
            (10_000, 10_000),
            (999.0, 799.0),
        ));
        let moved = LayoutRect::new((968, 768), (400, 300));
        assert_eq!(desktop.target(floating), Some(moved));

        assert!(desktop.toggle_focused_floating((1, 1)));
        assert!(!desktop.is_floating(floating));
        assert!(desktop.toggle_focused_floating((1, 1)));
        assert_eq!(desktop.target(floating), Some(moved));
    }

    #[test]
    fn centering_a_floating_window_keeps_its_size_inside_a_strutted_work_area() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let work_area = LayoutRect::new((40, 60), (900, 700));
        assert!(desktop.set_output_work_areas(&[("test".to_owned(), work_area)]));
        let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(tiled));

        // a tiled window has no floating geometry to move
        assert!(!desktop.center_focused_floating());

        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(floating));
        let origin = desktop.target(floating).unwrap_or(work_area);
        assert!(desktop.update_floating_grab(
            floating,
            origin,
            GrabKind::Move,
            None,
            (10_000, 10_000),
            (999.0, 799.0),
        ));

        assert!(desktop.center_focused_floating());
        let centered = LayoutRect::new(
            (
                work_area.location.0 + (work_area.size.0 - origin.size.0) / 2,
                work_area.location.1 + (work_area.size.1 - origin.size.1) / 2,
            ),
            origin.size,
        );
        assert_eq!(desktop.target(floating), Some(centered));

        // a centered window is already centered
        assert!(!desktop.center_focused_floating());

        // the move is remembered, so a float out and back restores it
        assert!(desktop.set_view_floating(floating, false, (1, 1)));
        assert!(desktop.set_view_floating(floating, true, (1, 1)));
        assert_eq!(desktop.target(floating), Some(centered));
    }

    #[test]
    fn unfloating_restores_the_tiled_slot_the_view_floated_out_of() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        for _ in 0..3 {
            let view = desktop.create_view(false).unwrap_or(ViewId(0));
            assert!(desktop.map_view(view));
        }
        let order = desktop.tiled_order();
        assert_eq!(order.len(), 3);
        let middle = order[1];

        // a float and back is a round trip, not a promotion to master
        assert!(desktop.set_view_floating(middle, true, (400, 300)));
        assert_eq!(desktop.tiled_order(), vec![order[0], order[2]]);
        assert!(desktop.set_view_floating(middle, false, (400, 300)));
        assert_eq!(desktop.tiled_order(), order);

        // the memory is one-shot: a second return has nothing to restore and
        // takes the front, so a float out and back cannot replay an old slot
        assert!(desktop.set_view_floating(middle, true, (400, 300)));
        assert!(desktop.remove_view(order[0]));
        assert!(desktop.set_view_floating(middle, false, (400, 300)));
        assert_eq!(desktop.tiled_order(), vec![middle, order[2]]);
    }

    #[test]
    fn unfloating_in_another_workspace_ignores_the_slot_left_behind() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let resident = desktop.create_view(false).unwrap_or(ViewId(0));
        let travelling = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(resident));
        assert!(desktop.map_view(travelling));
        let elsewhere = desktop.create_view_on_workspace(false, workspace(2));
        let elsewhere = elsewhere.unwrap_or(ViewId(0));
        assert!(desktop.map_view(elsewhere));

        // the slot belongs to the workspace it was recorded in, so a view that
        // floated away from one workspace enters another at the front
        assert!(desktop.set_view_floating(travelling, true, (400, 300)));
        assert!(
            desktop.move_view_to_workspace(
                travelling,
                desktop
                    .resolve_view_workspace_move(travelling, workspace(2), None)
                    .expect("destination")
            )
        );
        assert!(desktop.set_view_floating(travelling, false, (400, 300)));
        assert!(desktop.switch_workspace(workspace(2)));
        assert_eq!(desktop.tiled_order(), vec![travelling, elsewhere]);
    }

    #[test]
    fn explicit_floating_state_is_idempotent_and_does_not_require_focus() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let target = desktop.create_view(false).unwrap_or(ViewId(0));
        let focused = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(target));
        assert!(desktop.map_view(focused));
        assert_eq!(desktop.focused(), Some(focused));

        assert!(desktop.set_view_floating(target, true, (400, 300)));
        assert!(desktop.is_floating(target));
        assert_eq!(desktop.focused(), Some(focused));
        assert!(!desktop.set_view_floating(target, true, (400, 300)));

        assert!(desktop.set_view_floating(target, false, (400, 300)));
        assert!(!desktop.is_floating(target));
        assert_eq!(desktop.focused(), Some(focused));
    }

    #[test]
    fn all_floating_uses_one_workspace_target_and_preserves_ineligible_windows() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let tiled = desktop.create_view(false).unwrap_or(ViewId(0));
        let floating = desktop.create_view(true).unwrap_or(ViewId(0));
        let pinned = desktop.create_view(true).unwrap_or(ViewId(0));
        let covering = desktop.create_view(false).unwrap_or(ViewId(0));
        for id in [tiled, floating, pinned, covering] {
            assert!(desktop.map_view(id));
        }
        assert!(desktop.set_view_pinned(pinned, true).changed());
        assert!(desktop.set_maximized(covering, true));
        let sizes = [(tiled, (400, 300)), (floating, (420, 320))];

        assert_eq!(desktop.toggle_all_floating(&sizes), Some((true, 1)));
        assert!(desktop.is_floating(tiled));
        assert!(desktop.is_floating(floating));
        assert!(desktop.is_pinned(pinned));
        assert!(desktop.is_maximized(covering));

        assert_eq!(desktop.toggle_all_floating(&sizes), Some((false, 2)));
        assert!(!desktop.is_floating(tiled));
        assert!(!desktop.is_floating(floating));
        assert!(desktop.is_pinned(pinned));
        assert!(desktop.is_maximized(covering));
    }

    #[test]
    fn keyboard_floating_move_steps_inside_the_work_area_and_clamps_at_every_edge() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let work_area = LayoutRect::new((40, 60), (900, 700));
        assert!(desktop.set_output_work_areas(&[("test".to_owned(), work_area)]));
        let view = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));
        let origin = desktop
            .target(view)
            .unwrap_or(LayoutRect::new((0, 0), (1, 1)));
        assert_eq!(origin, LayoutRect::new((170, 170), (640, 480)));

        assert!(desktop.move_focused_floating(Direction::Left));
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((120, 170), (640, 480)))
        );
        assert!(desktop.move_focused_floating(Direction::Down));
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((120, 220), (640, 480)))
        );

        // every step keeps a recoverable strip on screen, and a window already
        // against an edge reports no change rather than drifting further
        for _ in 0..20 {
            desktop.move_focused_floating(Direction::Left);
            desktop.move_focused_floating(Direction::Up);
        }
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((-568, -388), (640, 480)))
        );
        assert!(!desktop.move_focused_floating(Direction::Left));
        assert!(!desktop.move_focused_floating(Direction::Up));

        for _ in 0..40 {
            desktop.move_focused_floating(Direction::Right);
            desktop.move_focused_floating(Direction::Down);
        }
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((908, 728), (640, 480)))
        );
        assert!(!desktop.move_focused_floating(Direction::Right));
        assert!(!desktop.move_focused_floating(Direction::Down));

        // the move is remembered, so a float out and back restores it
        let moved = desktop.target(view);
        assert!(desktop.set_view_floating(view, false, (1, 1)));
        assert!(desktop.set_view_floating(view, true, (1, 1)));
        assert_eq!(desktop.target(view), moved);
    }

    /// a keyboard resize anchors the top-left corner and is bounded by one
    /// clamp holding the rule bounds overlaid onto the client's own hints
    #[test]
    fn keyboard_floating_resize_anchors_the_top_left_within_one_clamp() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let view = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((180, 160), (640, 480)))
        );

        assert!(desktop.resize_focused_floating(ResizeAxis::Horizontal, ResizeDirection::Grow));
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((180, 160), (690, 480)))
        );
        assert!(desktop.resize_focused_floating(ResizeAxis::Vertical, ResizeDirection::Shrink));
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((180, 160), (690, 430)))
        );

        // a client maximum bounds the compositor's request. Border width is on
        // both sides of the content, so a 500 content maximum is a 504 outer
        assert!(desktop.set_size_hints(
            view,
            crate::desktop::WindowSizeHints {
                minimum: Some((600, 200)),
                maximum: Some((500, 400)),
                aspect: None,
            },
        ));
        assert!(desktop.resize_focused_floating(ResizeAxis::Horizontal, ResizeDirection::Grow));
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((180, 160), (504, 404)))
        );
    }

    #[test]
    fn a_rule_size_bound_overrides_the_client_hint_from_the_first_frame() {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/floating.lua"),
            br#"sweets.window_rule({ app_id = "fixed", floating = true, max_size = { 300, 200 } })"#,
        )
        .unwrap_or_else(|error| panic!("rule should load: {error}"));
        let policy = config
            .resolve_opening_policy(&sweets_config::ViewIdentity::xdg(
                Some("fixed".to_owned()),
                None,
                false,
                false,
            ))
            .unwrap_or_else(|error| panic!("rule should resolve: {error}"));

        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let view = desktop.create_view(false).unwrap_or(ViewId(0));
        // a client reporting one fixed size the rule then overrides
        assert!(desktop.set_size_hints(
            view,
            crate::desktop::WindowSizeHints {
                minimum: Some((900, 700)),
                maximum: Some((900, 700)),
                aspect: None,
            },
        ));
        desktop.apply_opening_policy(view, &policy, true, None);
        assert!(desktop.map_view(view));

        // 300x200 content plus a border on both sides, centered in the output
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((348, 298), (304, 204)))
        );
        // the bound holds against a grow, and the client minimum it replaced
        // can no longer push the window back past it
        assert!(!desktop.resize_focused_floating(ResizeAxis::Horizontal, ResizeDirection::Grow));
    }

    #[test]
    fn top_left_resize_pins_opposite_edges_and_enforces_minimum() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let view = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));
        let origin = desktop
            .begin_floating_grab(view)
            .unwrap_or(LayoutRect::new((0, 0), (1, 1)));
        let top_left = ResizeEdge::new(true, false, true, false);

        assert!(desktop.update_floating_grab(
            view,
            origin,
            GrabKind::Resize(top_left),
            None,
            (100, 50),
            (0.0, 0.0),
        ));
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((280, 210), (540, 430)))
        );

        assert!(desktop.update_floating_grab(
            view,
            origin,
            GrabKind::Resize(top_left),
            None,
            (10_000, 10_000),
            (0.0, 0.0),
        ));
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new((756, 592), (64, 48)))
        );
    }

    #[test]
    fn floating_pointer_resize_tracks_each_pixel_with_size_hints() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let view = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));
        assert!(desktop.set_size_hints(
            view,
            crate::desktop::WindowSizeHints {
                minimum: Some((10, 17)),
                maximum: None,
                aspect: None,
            },
        ));
        let origin = desktop
            .begin_floating_grab(view)
            .unwrap_or(LayoutRect::new((0, 0), (1, 1)));
        let bottom_right = ResizeEdge::new(false, true, false, true);

        assert!(desktop.update_floating_grab(
            view,
            origin,
            GrabKind::Resize(bottom_right),
            None,
            (1, 1),
            (0.0, 0.0),
        ));
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new(
                origin.location,
                (origin.size.0 + 1, origin.size.1 + 1)
            ))
        );
        assert!(desktop.update_floating_grab(
            view,
            origin,
            GrabKind::Resize(bottom_right),
            None,
            (2, 2),
            (0.0, 0.0),
        ));
        assert_eq!(
            desktop.target(view),
            Some(LayoutRect::new(
                origin.location,
                (origin.size.0 + 2, origin.size.1 + 2)
            ))
        );
    }

    #[test]
    fn floating_drag_keeps_cross_output_geometry_through_commits_and_drop() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            crate::desktop::OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            crate::desktop::OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        let view = desktop.create_view(true).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));
        let origin = desktop
            .begin_floating_grab(view)
            .unwrap_or(LayoutRect::new((0, 0), (1, 1)));
        assert!(desktop.begin_move_overlay(view));

        assert!(desktop.update_floating_grab(
            view,
            origin,
            GrabKind::Move,
            None,
            (900, 0),
            (1_000.0, 300.0),
        ));
        let dropped = desktop.target(view);
        assert_eq!(dropped, Some(LayoutRect::new((980, 60), (640, 480))));
        desktop.retile_all();
        assert_eq!(desktop.target(view), dropped);
        let border = desktop.border_width(view).saturating_mul(2);
        let committed_size = dropped
            .map(|geometry| {
                (
                    geometry.size.0.saturating_sub(border),
                    geometry.size.1.saturating_sub(border),
                )
            })
            .unwrap_or_default();
        assert!(!desktop.sync_floating_committed_size(view, committed_size));
        assert_eq!(desktop.target(view), dropped);

        assert!(desktop.cancel_floating_move(view, origin));
        assert_eq!(desktop.target(view), Some(origin));
        assert!(desktop.begin_move_overlay(view));
        assert!(desktop.update_floating_grab(
            view,
            origin,
            GrabKind::Move,
            None,
            (900, 0),
            (1_000.0, 300.0),
        ));
        assert!(desktop.finish_floating_move(view, (1_000.0, 300.0)));
        assert!(!desktop.sync_floating_committed_size(view, committed_size));

        assert_eq!(desktop.output_name_for_view(view), Some("right"));
        assert_eq!(desktop.selected_output_name(), Some("right"));
        assert_eq!(desktop.target(view), dropped);
        assert!(desktop.is_floating(view));
        assert_eq!(desktop.focused(), Some(view));
    }
}
