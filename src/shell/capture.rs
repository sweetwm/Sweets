use smithay::utils::{Logical, Point, Size};

use crate::desktop::ViewId;

use super::{SceneElement, SceneViewImage, ShellState};

pub(crate) struct ViewCaptureScene {
    pub(crate) view_id: ViewId,
    pub(crate) output_name: String,
    pub(crate) logical_size: Size<i32, Logical>,
    pub(crate) cursor_offset: Point<f64, Logical>,
    pub(crate) elements: Vec<SceneElement>,
    /// Whether a block-out rule replaced this view's own content
    pub(crate) blocked: bool,
}

impl ShellState {
    /// Whether any view drawn on one output is replaced in this scene
    pub(crate) fn output_has_block_out(
        &self,
        output_name: &str,
        purpose: crate::capture::ScenePurpose,
    ) -> bool {
        self.views.iter().any(|view| {
            self.presented_output_name(view.id()) == Some(output_name)
                && purpose.blocks(view.appearance_decision().block_out_from())
        }) || self.outgoing_of(|_| true).any(|presentation| {
            presentation.output_name() == output_name
                && purpose.blocks(presentation.block_out_from())
        }) || self.any_unmanaged_x11_blocked(purpose)
    }

    /// One view's own capture scene, for one purpose
    pub(crate) fn view_capture_scene(
        &self,
        view_id: ViewId,
        purpose: crate::capture::ScenePurpose,
    ) -> Option<ViewCaptureScene> {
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
        let blocked = purpose.blocks(frame.appearance().block_out_from());
        let elements = if blocked {
            vec![SceneElement::Border(
                crate::shell::appearance::visual::block_out_fill(
                    smithay::backend::renderer::element::Id::new(),
                    Default::default(),
                    smithay::utils::Rectangle::from_size(projection.logical_size),
                    frame.output_name(),
                    false,
                    false,
                ),
            )]
        } else {
            vec![SceneElement::Surface(surface)]
        };
        Some(ViewCaptureScene {
            view_id,
            output_name: frame.output_name().to_owned(),
            logical_size: projection.logical_size,
            cursor_offset: projection.cursor_offset,
            elements,
            blocked,
        })
    }
}
