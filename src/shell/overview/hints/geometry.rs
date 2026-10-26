use smithay::{
    desktop::PopupManager,
    utils::{Logical, Rectangle},
};

use crate::{
    desktop::{ViewId, overview::OverviewTile},
    shell::ShellState,
};

pub(super) struct HintTarget {
    pub(super) view: ViewId,
    pub(super) output: String,
    pub(super) clip: Rectangle<i32, Logical>,
}

impl ShellState {
    pub(super) fn overview_hint_targets(
        &self,
        tiles: &[OverviewTile],
        pending: bool,
    ) -> Vec<HintTarget> {
        let order = self.visual_presentation_order();
        let mut targets = Vec::new();
        for tile in tiles {
            let Some(bounds) = self.desktop.overview_output_bounds(&tile.output_name) else {
                continue;
            };
            let output = Rectangle::new(bounds.location.into(), bounds.size.into());
            let mut covers = Vec::new();
            for view in order.iter().filter(|view| tile.views.contains(view)) {
                let frame = if pending {
                    self.window_visual_frame_for_scene(*view)
                } else {
                    self.window_visual_frame(*view)
                };
                let Some(frame) = frame
                    .filter(|frame| frame.has_root_buffer() && frame.appearance().opacity() > 0.0)
                else {
                    continue;
                };
                covers.extend(
                    PopupManager::popups_for_surface(frame.root())
                        .filter(|(popup, _)| self.popup_is_mapped(popup.wl_surface()))
                        .map(|(popup, offset)| {
                            tile.projection.visibility(
                                frame
                                    .geometry()
                                    .popup_projection(
                                        offset,
                                        crate::shell::popup::effective_geometry(&popup),
                                    )
                                    .visibility,
                            )
                        }),
                );
                let Some(rect) = tile
                    .projection
                    .visibility(frame.geometry().outer_rectangle())
                    .intersection(output)
                else {
                    continue;
                };
                let clip = rect
                    .subtract_rects(covers.iter().copied())
                    .into_iter()
                    .filter(|clip| clip.size.w >= 30 && clip.size.h >= 28)
                    .max_by_key(|part| i64::from(part.size.w) * i64::from(part.size.h));
                covers.push(rect);
                if let Some(clip) = clip
                    && !targets
                        .iter()
                        .any(|target: &HintTarget| target.view == *view)
                {
                    targets.push(HintTarget {
                        view: *view,
                        output: tile.output_name.clone(),
                        clip,
                    });
                }
            }
        }
        targets
    }
}
