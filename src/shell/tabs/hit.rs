use super::super::ShellState;
use super::geometry::{bar_rectangle, drop_position, tab_rectangle};
use crate::{
    desktop::{TabDrop, ViewId},
    layout::LayoutRect,
};
use smithay::utils::{Logical, Rectangle};

/// tab button or the neutral space within its bar
#[derive(Clone, Copy)]
pub(crate) struct TabHit {
    member: Option<ViewId>,
    owner: ViewId,
    pub(in crate::shell) insertion: Option<TabInsertion>,
}

/// one displayed insertion boundary with a live member anchor
#[derive(Clone, Copy)]
pub(in crate::shell) struct TabInsertion {
    pub(in crate::shell) owner: ViewId,
    pub(in crate::shell) target: TabDrop,
    pub(in crate::shell) marker: LayoutRect,
}

impl TabHit {
    /// gaps consume bar input without selecting a member
    pub(crate) fn member(self) -> Option<ViewId> {
        self.member
    }

    /// member or bar owner used for pointer focus
    pub(crate) fn view(self) -> ViewId {
        self.member.unwrap_or(self.owner)
    }
}

impl ShellState {
    pub(in crate::shell) fn tab_under(
        &self,
        id: ViewId,
        frame: &super::super::appearance::window::WindowVisualFrame<'_>,
        point: smithay::utils::Point<f64, Logical>,
    ) -> Option<TabHit> {
        let bar = self.presented_tab_bar(id)?;
        let placement = self.tab_placement(id, frame, &bar);
        if placement
            .clip
            .is_some_and(|clip| !clip.to_f64().contains(point))
        {
            return None;
        }
        let project = |mut rect: LayoutRect| {
            if let Some((anchor, scale, offset, alpha)) = placement.transform {
                if alpha <= 0.0 {
                    return None;
                }
                rect = super::super::transition::motion::transform_layout_rect(
                    rect, anchor, scale, offset,
                )?;
            }
            Some(rect)
        };
        let bounds = project(bar_rectangle(&bar, placement.outer))?;
        if !Rectangle::<i32, Logical>::new(bounds.location.into(), bounds.size.into())
            .to_f64()
            .contains(point)
        {
            return None;
        }
        let member = bar.members.iter().enumerate().find_map(|(index, member)| {
            let rect = project(tab_rectangle(&bar, placement.outer, index))?;
            Rectangle::<i32, Logical>::new(rect.location.into(), rect.size.into())
                .to_f64()
                .contains(point)
                .then_some(*member)
        });
        // retained chrome can still name the tab that this grab already detached
        let live = self
            .desktop
            .group_membership(id)
            .filter(|membership| membership.id == bar.group)
            .map(|_| self.desktop.group_members(id))
            .unwrap_or_default();
        let candidates = bar
            .members
            .iter()
            .enumerate()
            .filter_map(|(index, member)| {
                Some((
                    *member,
                    project(tab_rectangle(&bar, placement.outer, index))?,
                ))
            });
        let insertion =
            drop_position(bounds, point.x, &live, candidates).and_then(|(target, x)| {
                let width = bounds.size.0.min(2);
                let marker = LayoutRect::new(
                    (
                        (x - width / 2)
                            .clamp(bounds.location.0, bounds.location.0 + bounds.size.0 - width),
                        bounds.location.1,
                    ),
                    (width, bounds.size.1),
                );
                let marker = if let Some(clip) = placement.clip {
                    let rect =
                        Rectangle::<i32, Logical>::new(marker.location.into(), marker.size.into())
                            .intersection(clip)?;
                    LayoutRect::new(rect.loc.into(), rect.size.into())
                } else {
                    marker
                };
                Some(TabInsertion {
                    owner: id,
                    target,
                    marker,
                })
            });
        Some(TabHit {
            member,
            owner: id,
            insertion,
        })
    }

    pub(in crate::shell) fn tab_press_region(&self, member: ViewId) -> Option<LayoutRect> {
        self.visual_presentation_order().into_iter().find_map(|id| {
            let bar = self.presented_tab_bar(id)?;
            if !bar.members.contains(&member) {
                return None;
            }
            let frame = self.window_visual_frame(id)?;
            let placement = self.tab_placement(id, &frame, &bar);
            let mut rect = bar_rectangle(&bar, placement.outer);
            if let Some((anchor, scale, offset, _)) = placement.transform {
                rect = super::super::transition::motion::transform_layout_rect(
                    rect, anchor, scale, offset,
                )?;
            }
            if let Some(clip) = placement.clip {
                let clipped =
                    Rectangle::<i32, Logical>::new(rect.location.into(), rect.size.into())
                        .intersection(clip)?;
                rect = LayoutRect::new(clipped.loc.into(), clipped.size.into());
            }
            Some(rect)
        })
    }
}
