use super::{DesktopState, ViewId, ViewLifecycle, ViewMode, ViewPresentation, WorkspaceId};
use crate::layout::LayoutRect;

mod drop;

// A tiled drag needs a free-moving render target while the authoritative
// layout temporarily assigns its slot to the remaining tiled views.
#[derive(Clone, Copy)]
pub(super) struct TiledMoveVisual {
    pub(super) view_id: ViewId,
    pub(super) target: LayoutRect,
}

pub(crate) struct TiledMove {
    view_id: ViewId,
    workspace: WorkspaceId,
    origin: LayoutRect,
    slots: Vec<(ViewId, LayoutRect)>,
}

pub(crate) struct TiledMoveFinish {
    pub(crate) workspace_changed: bool,
}

impl TiledMove {
    pub(crate) fn view_id(&self) -> ViewId {
        self.view_id
    }
}

impl DesktopState {
    pub(crate) fn move_overlay(&self) -> Option<ViewId> {
        self.move_overlay
    }

    pub(crate) fn begin_move_overlay(&mut self, id: ViewId) -> bool {
        if !self.is_focusable(id) || self.move_overlay.is_some() {
            return false;
        }
        self.move_overlay = Some(id);
        true
    }

    pub(crate) fn clear_move_overlay(&mut self, id: ViewId) -> bool {
        if self.move_overlay != Some(id) {
            return false;
        }
        self.move_overlay = None;
        true
    }

    pub(crate) fn begin_tiled_move(&mut self, id: ViewId) -> Option<TiledMove> {
        if self.tiled_move_visual.is_some() || self.move_overlay().is_some() {
            return None;
        }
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
        let grab = TiledMove {
            view_id: id,
            workspace,
            origin,
            slots,
        };
        self.tiled_move_visual = Some(TiledMoveVisual {
            view_id: id,
            target: origin,
        });
        if !self.begin_move_overlay(id) {
            self.tiled_move_visual = None;
            return None;
        }
        self.retile_workspace(workspace);
        Some(grab)
    }

    pub(crate) fn update_tiled_move(&mut self, grab: &TiledMove, delta: (i32, i32)) -> bool {
        if !self.tiled_move_is_active(grab.view_id) {
            return false;
        }
        let Some(_view) = self.views.iter().find(|view| {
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
        let Some(visual) = self
            .tiled_move_visual
            .as_mut()
            .filter(|visual| visual.view_id == grab.view_id)
        else {
            return false;
        };
        if visual.target == target {
            return false;
        }
        visual.target = target;
        true
    }

    pub(crate) fn cancel_tiled_move(&mut self, grab: &TiledMove) {
        if self.clear_tiled_move_visual(grab.view_id) {
            self.clear_move_overlay(grab.view_id);
            self.retile_workspace(grab.workspace);
        }
    }

    pub(super) fn clear_tiled_move_visual(&mut self, id: ViewId) -> bool {
        if !self.tiled_move_is_active(id) {
            return false;
        }
        self.tiled_move_visual = None;
        true
    }

    pub(super) fn participates_in_tiled_layout(&self, id: ViewId) -> bool {
        self.participates_in_layout(id)
            && self
                .tiled_move_visual
                .is_none_or(|visual| visual.view_id != id)
    }

    fn tiled_move_is_active(&self, id: ViewId) -> bool {
        self.tiled_move_visual
            .is_some_and(|visual| visual.view_id == id)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        desktop::{DesktopState, Direction, OutputDescriptor, ViewId},
        layout::LayoutRect,
    };

    #[test]
    fn tiled_drag_reflows_vacated_slot_and_places_without_floating() {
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
        assert_eq!(
            desktop.target(right),
            Some(LayoutRect::new((0, 0), (1000, 600)))
        );
        assert_eq!(
            desktop.target(left),
            Some(LayoutRect::new((0, 0), (500, 600)))
        );
        assert!(desktop.update_tiled_move(&grab, (500, 0)));
        assert!(!desktop.is_floating(left));
        assert_eq!(
            desktop.target(left),
            Some(LayoutRect::new((500, 0), (500, 600)))
        );

        let finish = desktop.finish_tiled_move(&grab, (750.0, 300.0));
        assert!(finish.is_some());
        assert!(!finish.is_some_and(|finish| finish.workspace_changed));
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

    #[test]
    fn deck_drag_repopulates_both_tiled_slots() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let oldest = desktop.create_view(false).unwrap_or(ViewId(0));
        let stack = desktop.create_view(false).unwrap_or(ViewId(0));
        let master = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(oldest));
        assert!(desktop.map_view(stack));
        assert!(desktop.map_view(master));
        assert!(desktop.set_layout(crate::layout::LayoutKind::Deck));

        let Some(grab) = desktop.begin_tiled_move(master) else {
            panic!("deck master should start a tiled move");
        };
        assert_eq!(desktop.move_overlay(), Some(master));
        assert!(desktop.is_visible(stack));
        assert!(desktop.is_visible(oldest));
        assert_ne!(desktop.target(stack), desktop.target(oldest));

        desktop.cancel_tiled_move(&grab);
        assert!(desktop.is_visible(master));
        assert!(desktop.is_visible(stack));
        assert!(!desktop.is_visible(oldest));
    }

    #[test]
    fn tiled_drag_rehomes_into_the_workspace_under_the_drop() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        let survivor = desktop.create_view(false).unwrap_or(ViewId(0));
        let dragged = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(survivor));
        assert!(desktop.map_view(dragged));

        assert!(desktop.focus_output(Direction::Right));
        let destination = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(destination));
        assert!(desktop.focus_output(Direction::Left));
        desktop.focus(dragged);

        let grab = desktop.begin_tiled_move(dragged);
        assert!(grab.is_some());
        let Some(grab) = grab else {
            return;
        };
        assert!(desktop.update_tiled_move(&grab, (900, 0)));
        let finish = desktop.finish_tiled_move(&grab, (1_000.0, 300.0));

        assert!(finish.is_some_and(|finish| finish.workspace_changed));
        assert_eq!(desktop.output_name_for_view(dragged), Some("right"));
        assert_eq!(desktop.selected_output_name(), Some("right"));
        assert!(!desktop.is_floating(dragged));
        assert_eq!(
            desktop.target(survivor),
            Some(LayoutRect::new((0, 0), (800, 600)))
        );
        assert_eq!(
            desktop.target(dragged),
            Some(LayoutRect::new((800, 0), (500, 700)))
        );
        assert_eq!(
            desktop.target(destination),
            Some(LayoutRect::new((1_300, 0), (500, 700)))
        );
        assert_eq!(desktop.focused(), Some(dragged));
    }
}
