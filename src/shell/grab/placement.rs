//! a move changes its drop preview without changing its carried rectangle
use super::{ShellState, WindowGrabStart};
use crate::desktop::{MoveDropIntent, MovePoint, TiledMove};

impl WindowGrabStart {
    pub(super) fn move_drop(&self) -> Option<&TiledMove> {
        match self {
            Self::Tiled(grab) => Some(grab),
            Self::Floating {
                drop: Some(grab), ..
            } if grab.drop_intent() == Some(MoveDropIntent::Tiled) => Some(grab),
            _ => None,
        }
    }

    pub(super) fn tiled_drop(&self) -> Option<&TiledMove> {
        self.move_drop()
            .filter(|grab| grab.drop_intent() != Some(MoveDropIntent::Floating))
    }
}

impl ShellState {
    pub(crate) fn toggle_window_move_placement(
        &mut self,
        grab: &mut WindowGrabStart,
        point: MovePoint,
    ) -> bool {
        let context = match grab {
            WindowGrabStart::Tiled(grab)
            | WindowGrabStart::Floating {
                drop: Some(grab), ..
            } => grab,
            _ => {
                tracing::debug!(view = ?grab.view_id(), "move placement toggle unavailable");
                return false;
            }
        };
        if !context.toggle_drop_intent() {
            return false;
        }
        self.desktop.mark_move_overlay_moved(context.view_id());
        if let Some(drop) = grab.tiled_drop() {
            self.refresh_insert_hint(drop, point);
        } else {
            self.clear_insert_hint();
        }
        true
    }
}
