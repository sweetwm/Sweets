use super::{DesktopState, ViewId, ViewLifecycle, ViewMode, ViewPresentation, WorkspaceId};
use crate::layout::LayoutRect;

pub(crate) struct TiledMove {
    view_id: ViewId,
    workspace: WorkspaceId,
    origin: LayoutRect,
    slots: Vec<(ViewId, LayoutRect)>,
}

impl TiledMove {
    pub(crate) fn view_id(&self) -> ViewId {
        self.view_id
    }

    pub(crate) fn origin(&self) -> LayoutRect {
        self.origin
    }
}

impl DesktopState {
    pub(crate) fn begin_tiled_move(&mut self, id: ViewId) -> Option<TiledMove> {
        let view = self.view(id)?;
        if view.lifecycle != ViewLifecycle::Mapped
            || view.mode != ViewMode::Tiled
            || view.presentation != ViewPresentation::Normal
            || view.minimized
        {
            return None;
        }

        let workspace = view.workspace;
        let origin = view.target?;
        let slots = self
            .workspace(workspace)?
            .tiled_order
            .iter()
            .filter_map(|candidate| {
                self.participates_in_layout(*candidate)
                    .then(|| self.target(*candidate).map(|target| (*candidate, target)))
                    .flatten()
            })
            .collect();
        self.focus(id);
        Some(TiledMove {
            view_id: id,
            workspace,
            origin,
            slots,
        })
    }

    pub(crate) fn update_tiled_move(&mut self, grab: &TiledMove, delta: (i32, i32)) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| {
            view.id == grab.view_id
                && view.workspace == grab.workspace
                && view.lifecycle == ViewLifecycle::Mapped
                && view.mode == ViewMode::Tiled
                && view.presentation == ViewPresentation::Normal
                && !view.minimized
        }) else {
            return false;
        };
        let target = LayoutRect::new(
            (
                grab.origin.location.0.saturating_add(delta.0),
                grab.origin.location.1.saturating_add(delta.1),
            ),
            grab.origin.size,
        );
        if view.target == Some(target) {
            return false;
        }
        view.target = Some(target);
        true
    }

    pub(crate) fn finish_tiled_move(&mut self, grab: &TiledMove, point: (f64, f64)) -> bool {
        let target = grab
            .slots
            .iter()
            .find_map(|(id, slot)| contains(*slot, point).then_some(*id));
        let reordered = target
            .filter(|target| *target != grab.view_id)
            .is_some_and(|target| self.place_tiled_at(grab, target));
        self.retile_workspace(grab.workspace);
        reordered
    }

    pub(crate) fn cancel_tiled_move(&mut self, grab: &TiledMove) {
        self.retile_workspace(grab.workspace);
    }

    fn place_tiled_at(&mut self, grab: &TiledMove, target: ViewId) -> bool {
        let Some(workspace) = self.workspace_mut(grab.workspace) else {
            return false;
        };
        let Some(from) = workspace
            .tiled_order
            .iter()
            .position(|id| *id == grab.view_id)
        else {
            return false;
        };
        let Some(to) = workspace.tiled_order.iter().position(|id| *id == target) else {
            return false;
        };
        if from == to {
            return false;
        }

        workspace.tiled_order.remove(from);
        workspace
            .tiled_order
            .insert(to.min(workspace.tiled_order.len()), grab.view_id);
        true
    }
}

fn contains(slot: LayoutRect, point: (f64, f64)) -> bool {
    point.0 >= f64::from(slot.location.0)
        && point.0 < f64::from(slot.location.0.saturating_add(slot.size.0))
        && point.1 >= f64::from(slot.location.1)
        && point.1 < f64::from(slot.location.1.saturating_add(slot.size.1))
}

#[cfg(test)]
mod tests {
    use crate::{
        desktop::{DesktopState, OutputDescriptor, ViewId},
        layout::LayoutRect,
    };

    #[test]
    fn tiled_drag_places_without_changing_window_mode() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let right = desktop.create_view(false).unwrap_or(ViewId(0));
        let left = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(right));
        assert!(desktop.map_view(left));

        let grab = desktop.begin_tiled_move(left);
        assert!(grab.is_some());
        let Some(grab) = grab else {
            return;
        };
        assert!(desktop.update_tiled_move(&grab, (500, 0)));
        assert!(!desktop.is_floating(left));
        assert_eq!(
            desktop.target(left),
            Some(LayoutRect::new((500, 0), (500, 600)))
        );

        assert!(desktop.finish_tiled_move(&grab, (750.0, 300.0)));
        assert!(!desktop.is_floating(left));
        assert_eq!(
            desktop.target(right),
            Some(LayoutRect::new((0, 0), (500, 600)))
        );
        assert_eq!(
            desktop.target(left),
            Some(LayoutRect::new((500, 0), (500, 600)))
        );
        assert_eq!(desktop.focused(), Some(left));
    }
}
