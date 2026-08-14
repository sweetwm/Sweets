use smithay::wayland::compositor::Barrier;

use crate::{
    animation::{AnimationTarget, TransitionId},
    desktop::ViewId,
    layout::LayoutRect,
};

use super::{SceneBlur, SceneSnapshot};

pub(super) struct ClosingPresentation {
    pub(super) view_id: ViewId,
    pub(super) x11: bool,
    pub(super) output_name: String,
    pub(super) barrier: Barrier,
    pub(super) held_focus: bool,
    pub(super) snapshots: Vec<SceneSnapshot>,
    pub(super) effects: Vec<SceneBlur>,
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
    pub(super) spec: sweets_config::AnimationSpec,
    pub(super) animation_enabled: bool,
    pub(super) phase: ClosingPhase,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ClosingPhase {
    Waiting,
    Animating(TransitionId),
}

impl ClosingPresentation {
    pub(super) const fn target(&self) -> AnimationTarget {
        AnimationTarget::Closing(self.view_id)
    }

    pub(super) const fn transition(&self) -> Option<TransitionId> {
        match self.phase {
            ClosingPhase::Waiting => None,
            ClosingPhase::Animating(transition) => Some(transition),
        }
    }

    pub(super) const fn is_waiting(&self) -> bool {
        matches!(self.phase, ClosingPhase::Waiting)
    }

    pub(super) fn start(&mut self, transition: TransitionId) {
        self.phase = ClosingPhase::Animating(transition);
        self.held_focus = false;
    }

    pub(super) fn disable_animation(&mut self) {
        self.animation_enabled = false;
    }
}
