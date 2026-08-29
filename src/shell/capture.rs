use smithay::utils::{Logical, Point, Size};

use crate::desktop::ViewId;

use super::{SceneElement, SceneViewImage, ShellState};

pub(crate) struct ViewCaptureScene {
    pub(crate) view_id: ViewId,
    pub(crate) output_name: String,
    pub(crate) logical_size: Size<i32, Logical>,
    pub(crate) cursor_offset: Point<f64, Logical>,
    pub(crate) elements: Vec<SceneElement>,
}

impl ShellState {
    pub(crate) fn view_capture_scene(&self, view_id: ViewId) -> Option<ViewCaptureScene> {
        if !self.desktop.is_mapped(view_id) {
            return None;
        }
        let frame = self.window_visual_frame(view_id)?;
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
        Some(ViewCaptureScene {
            view_id,
            output_name: frame.output_name().to_owned(),
            logical_size: projection.logical_size,
            cursor_offset: projection.cursor_offset,
            elements: vec![SceneElement::Surface(surface)],
        })
    }
}
