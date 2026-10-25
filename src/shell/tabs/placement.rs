use super::super::{ShellState, appearance::window::WindowVisualFrame};
use crate::{
    desktop::{GroupId, TabBar, ViewId},
    layout::LayoutRect,
};
use smithay::utils::{Logical, Rectangle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell) struct TabMotionSource {
    pub(in crate::shell) member: ViewId,
    group: GroupId,
    pub(in crate::shell) carrier: ViewId,
}

/// one sampled placement shared by drawing and pointer hit testing
pub(in crate::shell) struct TabPlacement {
    pub(in crate::shell) outer: LayoutRect,
    pub(in crate::shell) transform: Option<(LayoutRect, f64, (i32, i32), f32)>,
    pub(in crate::shell) clip: Option<Rectangle<i32, Logical>>,
    pub(in crate::shell) output_name: String,
    pub(in crate::shell) confined: bool,
    pub(in crate::shell) special: bool,
}

impl ShellState {
    pub(in crate::shell) fn tab_motion_source(
        &self,
        id: ViewId,
        bar: &TabBar,
        source: &[ViewId],
    ) -> Option<TabMotionSource> {
        let carrier = self.tab_motion_carrier(id, bar).or_else(|| {
            source.iter().copied().find(|carrier| {
                *carrier != id
                    && bar.members.contains(carrier)
                    && self
                        .presented_tab_bar(*carrier)
                        .is_some_and(|previous| previous.group == bar.group)
            })
        })?;
        Some(TabMotionSource {
            member: id,
            group: bar.group,
            carrier,
        })
    }

    fn tab_motion_carrier(&self, id: ViewId, bar: &TabBar) -> Option<ViewId> {
        if self.desktop.move_overlay() == Some(id) {
            return None;
        }
        self.visual_batch()?
            .tab_sources
            .iter()
            .find(|source| {
                source.member == id
                    && source.group == bar.group
                    && bar.members.contains(&source.carrier)
            })
            .map(|source| source.carrier)
    }

    pub(in crate::shell) fn tab_placement(
        &self,
        id: ViewId,
        frame: &WindowVisualFrame<'_>,
        bar: &TabBar,
    ) -> TabPlacement {
        let source_frame = self
            .tab_motion_carrier(id, bar)
            .and_then(|carrier| Some((carrier, self.window_visual_frame(carrier)?)));
        let carrier = source_frame.as_ref().map(|(carrier, _)| *carrier);
        let (id, frame) = source_frame
            .as_ref()
            .map_or((id, frame), |(carrier, frame)| (*carrier, frame));
        let mut placement = TabPlacement {
            outer: frame.geometry().outer(),
            transform: None,
            clip: frame.slide_clip().or(frame.output_clip()),
            output_name: frame.output_name().to_owned(),
            confined: frame.output_clip().is_some(),
            special: frame.special(),
        };
        if let Some(sample) = self.resize_scene_sample(id) {
            placement.outer = sample.drawn.outer;
            placement.transform = Some((
                sample.drawn.outer,
                1.0,
                (0, 0),
                if carrier.is_some() {
                    1.0
                } else {
                    sample.tab_alpha
                },
            ));
        } else if let Some(sample) = self.special_workspace_scene_sample(id) {
            placement.outer = sample.outer;
            placement.transform =
                Some((sample.outer, sample.scale, sample.offset, sample.visibility));
            placement.clip = frame.output_clip().map(|output| {
                let moved = Rectangle::new(
                    output.loc + smithay::utils::Point::from(sample.offset),
                    output.size,
                );
                output
                    .intersection(moved)
                    .unwrap_or_else(|| Rectangle::new(moved.loc, (0, 0).into()))
            });
        } else if bar.members.len() == 1
            && let Some(sample) = self.open_fade_scene_sample(id)
        {
            placement.outer = sample.outer;
            placement.transform = Some((sample.outer, sample.scale, sample.offset, sample.fade));
        }
        placement
    }
}
