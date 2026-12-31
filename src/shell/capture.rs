use smithay::utils::{Logical, Point, Size};
use sweets_config::BlockOutStyle;

use crate::{desktop::ViewId, layout::LayoutRect};

use super::{SceneElement, SceneViewImage, ShellState};

pub(crate) struct ViewCaptureScene {
    pub(crate) view_id: ViewId,
    pub(crate) output_name: String,
    pub(crate) logical_size: Size<i32, Logical>,
    pub(crate) cursor_offset: Option<Point<f64, Logical>>,
    pub(crate) elements: Vec<SceneElement>,
    pub(crate) blocked: bool,
}

impl ShellState {
    pub(crate) fn has_capture_block_out(&self, purpose: crate::capture::ScenePurpose) -> bool {
        // Popups and unconfined visuals can spill onto a neighbouring output.
        self.views.iter().any(|view| {
            self.desktop.is_mapped(view.id())
                && purpose.blocks(view.appearance_decision().block_out().from)
        }) || self
            .outgoing_of(|_| true)
            .any(|presentation| purpose.blocks(presentation.block_out().from))
            || self.any_unmanaged_x11_blocked(purpose)
    }

    /// one view's own capture scene, for one purpose
    pub(crate) fn view_capture_scene(
        &self,
        view_id: ViewId,
        purpose: crate::capture::ScenePurpose,
    ) -> Option<ViewCaptureScene> {
        if !self.desktop.is_mapped(view_id) || self.desktop.is_minimized(view_id) {
            return None;
        }
        let presented = self.window_visual_frame(view_id);
        let frame = presented.or_else(|| self.committed_window_capture_frame(view_id))?;
        if !frame.has_root_buffer() {
            return None;
        }

        let projection = frame.geometry().capture_projection();
        if projection.logical_size.w <= 0 || projection.logical_size.h <= 0 {
            return None;
        }
        let mut surface = frame.root_scene_surface(None);
        surface.location = projection.surface_location;
        surface.clip = Some(smithay::utils::Rectangle::from_size(
            projection.logical_size,
        ));
        surface.image = SceneViewImage::Unrelated;
        surface.protocol_blur = None;
        surface.special = false;
        if let Some(rounding) = &mut surface.rounding {
            rounding.geometry = smithay::utils::Rectangle::from_size(projection.logical_size);
        }
        let block_out = purpose.block_out(frame.appearance().block_out());
        let elements = match block_out {
            Some(BlockOutStyle::Hide) => Vec::new(),
            Some(BlockOutStyle::Black) => {
                // the view's own ID, so an unchanged fill is no damage
                let view = self.views.iter().find(|view| view.id() == view_id)?;
                vec![SceneElement::Border(view.block_out_element(
                    LayoutRect::new((0, 0), projection.logical_size.into()),
                    frame.output_name(),
                    false,
                    false,
                ))]
            }
            None => vec![SceneElement::Surface(surface)],
        };
        Some(ViewCaptureScene {
            view_id,
            output_name: frame.output_name().to_owned(),
            logical_size: projection.logical_size,
            cursor_offset: presented.is_some().then_some(projection.cursor_offset),
            elements,
            blocked: block_out.is_some(),
        })
    }
}
