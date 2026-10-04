//! Tab visibility uses the existing coordinated resize participant.
use crate::shell::{
    ShellState,
    relayout::{LayoutRepositionPolicy, ReadyRelayoutCandidate},
    transition::visibility::VisibilityDirection,
};
use crate::{desktop::ViewId, layout::LayoutRect};

impl ShellState {
    pub(in crate::shell) fn order_column_tab_fades(
        &self,
        order: &mut Vec<ViewId>,
        source: &[ViewId],
        members: &[ViewId],
    ) {
        // Tabs fade over their shown sibling, within that group's
        // stacking position. Ordinary occluded backgrounds still remain below.
        for id in members
            .iter()
            .filter(|id| self.tab_member_visibility(**id).is_some())
        {
            let Some(owner) = self.desktop.group_shown(*id).or_else(|| {
                source.iter().copied().find(|owner| {
                    self.presented_tab_bar(*owner)
                        .is_some_and(|bar| bar.members.contains(id))
                })
            }) else {
                continue;
            };
            order.retain(|member| member != id);
            if let Some(index) = order.iter().position(|member| *member == owner) {
                order.insert(index, *id);
            }
        }
    }

    pub(in crate::shell) fn tab_member_visibility(
        &self,
        id: ViewId,
    ) -> Option<VisibilityDirection> {
        self.views
            .iter()
            .find(|view| view.id() == id)?
            .motion
            .as_ref()?
            .as_resize()?
            .tab_visibility()
    }

    pub(in crate::shell) fn tab_source_is_drawable(
        &self,
        candidate: &ReadyRelayoutCandidate,
    ) -> bool {
        candidate.tab_visibility == Some(VisibilityDirection::Out)
            && candidate.source_content.size == candidate.target_content.size
            && self
                .views
                .iter()
                .find(|view| view.id() == candidate.id)
                .and_then(|view| view.motion.as_ref()?.as_resize())
                .is_some_and(|resize| resize.retains_source_content(candidate.source_content))
    }

    pub(in crate::shell) fn apply_column_tab_transition(
        &self,
        candidate: &mut ReadyRelayoutCandidate,
        policy: &LayoutRepositionPolicy,
        source: &[ViewId],
        target: &[ViewId],
    ) {
        let LayoutRepositionPolicy::TabbedColumn { view_id: owner } = policy else {
            return;
        };
        if candidate.id == *owner {
            return;
        }
        let collapsing = source.contains(&candidate.id)
            && !target.contains(&candidate.id)
            && self.desktop.group_members(*owner).contains(&candidate.id);
        let expanding = !source.contains(&candidate.id)
            && target.contains(&candidate.id)
            && self
                .presented_tab_bar(*owner)
                .is_some_and(|bar| bar.members.contains(&candidate.id));
        if collapsing {
            // Hidden clients are unfenced. Translate their covered source image
            // into the shared slot instead of growing past that image's bounds.
            let offset = (
                candidate.target_outer.location.0 - candidate.source_outer.location.0,
                candidate.target_outer.location.1 - candidate.source_outer.location.1,
            );
            candidate.target_outer =
                LayoutRect::new(candidate.target_outer.location, candidate.source_outer.size);
            candidate.target_content = LayoutRect::new(
                (
                    candidate.source_content.location.0 + offset.0,
                    candidate.source_content.location.1 + offset.1,
                ),
                candidate.source_content.size,
            );
            candidate.target_visual = candidate.target_visual.with_fade(0.0);
            candidate.tab_visibility = Some(VisibilityDirection::Out);
        } else if expanding {
            // The ready entering client covers its destination. Fade that image
            // from the old shared origin using the same rectangle size throughout.
            let offset = (
                candidate.source_outer.location.0 - candidate.target_outer.location.0,
                candidate.source_outer.location.1 - candidate.target_outer.location.1,
            );
            candidate.source_outer =
                LayoutRect::new(candidate.source_outer.location, candidate.target_outer.size);
            candidate.source_content = LayoutRect::new(
                (
                    candidate.target_content.location.0 + offset.0,
                    candidate.target_content.location.1 + offset.1,
                ),
                candidate.target_content.size,
            );
            if self.tab_member_visibility(candidate.id).is_none() {
                candidate.source_visual = candidate.source_visual.with_fade(0.0);
            }
            candidate.tab_visibility = Some(VisibilityDirection::In);
        }
    }
}
