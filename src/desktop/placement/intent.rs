//! placement intent changes without replacing the pointer-controlled move
use super::TiledMove;
use crate::{
    desktop::{DesktopState, ViewId, ViewMode, ViewPresentation},
    layout::LayoutRect,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoveDropIntent {
    Tiled,
    Floating,
}

impl TiledMove {
    pub(crate) fn drop_intent(&self) -> Option<MoveDropIntent> {
        self.intent
    }

    pub(crate) fn toggle_drop_intent(&mut self) -> bool {
        let Some(intent) = self.intent.as_mut() else {
            tracing::debug!(view = ?self.view_id, "move placement toggle refused");
            return false;
        };
        *intent = match intent {
            MoveDropIntent::Tiled => MoveDropIntent::Floating,
            MoveDropIntent::Floating => MoveDropIntent::Tiled,
        };
        tracing::debug!(view = ?self.view_id, ?intent, "changed move drop intent");
        true
    }
}

impl DesktopState {
    pub(crate) fn enable_move_placement(&self, grab: &mut TiledMove) {
        if grab.members.len() == 1 && !self.is_pinned(grab.view_id) {
            grab.intent = Some(MoveDropIntent::Tiled);
        }
    }

    pub(crate) fn floating_move_drop(&self, id: ViewId, origin: LayoutRect) -> Option<TiledMove> {
        let view = self.view(id)?;
        if !self.is_focusable(id)
            || view.mode != ViewMode::Floating
            || view.presentation != ViewPresentation::Normal
            || self.is_pinned(id)
        {
            return None;
        }
        if view.workspace.is_scratchpad() {
            tracing::debug!(?id, "release a scratchpad before tiling it");
            return None;
        }
        Some(TiledMove {
            view_id: id,
            workspace: view.workspace,
            members: vec![id],
            visual_origin: origin,
            slots: Vec::new(),
            layout: self.workspace(view.workspace)?.layout,
            reorder_ratio: self.reorder_ratio,
            intent: Some(MoveDropIntent::Floating),
        })
    }

    pub(super) fn move_drop_visual(&self, grab: &TiledMove) -> Option<LayoutRect> {
        if self.move_overlay() != Some(grab.view_id)
            || self.workspace_for_view(grab.view_id) != Some(grab.workspace)
        {
            return None;
        }
        self.tiled_move_visual
            .filter(|visual| visual.view_id == grab.view_id)
            .map(|visual| visual.target)
            .or_else(|| {
                self.is_floating(grab.view_id)
                    .then(|| self.target(grab.view_id))
                    .flatten()
            })
    }

    pub(crate) fn finish_move_as_floating(
        &mut self,
        grab: &TiledMove,
        point: super::MovePoint,
        drawn: Option<LayoutRect>,
    ) -> Option<super::TiledMoveFinish> {
        if !self.is_focusable(grab.view_id) || grab.members.len() != 1 {
            return None;
        }
        let carried = self.move_drop_visual(grab)?;
        let visual = drawn.unwrap_or(carried);
        self.set_floating(grab.view_id, Some(visual));
        let workspace_changed = self.finish_floating_move(grab.view_id, point);
        Some(super::TiledMoveFinish {
            workspace_changed,
            released_outer: visual,
        })
    }
}
