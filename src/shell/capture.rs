use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    utils::{Logical, Point, Rectangle, Size},
};

use crate::desktop::ViewId;

use super::{SceneElement, SceneRounding, SceneSurface, ShellState, SurfaceDamagePolicy};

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
        let view = self.views.iter().find(|view| view.id() == view_id)?;
        let root = view.root_surface().clone();
        let has_buffer =
            with_renderer_surface_state(&root, |state| state.buffer().is_some()).unwrap_or(false);
        if !has_buffer {
            return None;
        }

        let (_, content) = self.presented_target(view_id)?;
        if content.size.0 <= 0 || content.size.1 <= 0 {
            return None;
        }
        let output_name = self.presented_output_name(view_id)?.to_owned();
        let appearance = self.presented_appearance(view);
        let capture_origin = Point::<i32, Logical>::from(content.location);
        let logical_size = Size::<i32, Logical>::from(content.size);
        let surface = SceneSurface {
            surface: root,
            location: view.surface_location(content) - capture_origin,
            clip: Some(Rectangle::from_size(logical_size)),
            visibility: None,
            output_name: output_name.clone(),
            snapshot_owner: None,
            damage_policy: if view.is_x11() {
                SurfaceDamagePolicy::FullOnFractionalScale
            } else {
                SurfaceDamagePolicy::Tracked
            },
            rounding: {
                let radius = appearance.corner_radius();
                (!radius.is_zero()).then_some(SceneRounding {
                    geometry: Rectangle::from_size(logical_size),
                    radius,
                })
            },
            opacity: appearance.opacity(),
            visual_scale: None,
            protocol_blur: None,
            optimized_blur_source: false,
            special: false,
        };
        Some(ViewCaptureScene {
            view_id,
            output_name,
            logical_size,
            cursor_offset: Point::from((
                -f64::from(capture_origin.x),
                -f64::from(capture_origin.y),
            )),
            elements: vec![SceneElement::Surface(surface)],
        })
    }
}
