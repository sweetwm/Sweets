use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Rectangle, Size},
};

use super::{
    SceneElement, SceneSurface, SceneViewImage, ShellState, SurfaceDamagePolicy,
    capture::ViewCaptureScene,
};
use crate::{capture::ScenePurpose, desktop::ViewId, layout::LayoutRect};

impl ShellState {
    pub(crate) fn preview_root(&self, id: ViewId) -> Option<&WlSurface> {
        self.views
            .iter()
            .find(|view| view.id() == id)
            .map(|view| view.root_surface())
    }

    pub(crate) fn preview_is_blocked(&self, id: ViewId, purpose: ScenePurpose) -> bool {
        self.views
            .iter()
            .find(|view| view.id() == id)
            .is_some_and(|view| purpose.blocks(view.appearance_decision().block_out_from()))
    }

    /// a passive reader of committed content, independent of workspace visibility
    pub(crate) fn window_preview_scene(
        &self,
        id: ViewId,
        output_name: &str,
        purpose: ScenePurpose,
    ) -> Option<ViewCaptureScene> {
        if !self.can_focus(id) {
            return None;
        }
        let view = self.views.iter().find(|view| view.id() == id)?;
        let size = view.committed_size()?;
        if size.0 <= 0
            || size.1 <= 0
            || !with_renderer_surface_state(view.root_surface(), |state| state.buffer().is_some())
                .unwrap_or(false)
        {
            return None;
        }
        let logical_size = Size::from(size);
        let rectangle = Rectangle::from_size(logical_size);
        let blocked = self.preview_is_blocked(id, purpose);
        let mut elements = Vec::new();
        if !blocked {
            elements.push(SceneElement::Surface(SceneSurface {
                surface: view.root_surface().clone(),
                location: view.surface_location(LayoutRect::new((0, 0), size)),
                clip: Some(rectangle),
                visibility: None,
                output_name: output_name.to_owned(),
                image: SceneViewImage::Unrelated,
                damage_policy: if view.is_x11() {
                    SurfaceDamagePolicy::FullOnFractionalScale
                } else {
                    SurfaceDamagePolicy::Tracked
                },
                rounding: None,
                opacity: self.presented_appearance(view).opacity(),
                snapshot_opacity: None,
                protocol_blur: None,
                optimized_blur_source: false,
                exclusive_output: true,
                special: false,
            }));
        }
        Some(ViewCaptureScene {
            view_id: id,
            output_name: output_name.to_owned(),
            logical_size,
            cursor_offset: Default::default(),
            elements,
            blocked,
        })
    }
}
