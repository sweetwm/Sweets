//! frame pacing for windows drawn on no output

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::{capture::ScenePurpose, desktop::ViewId};

use super::{ShellState, View};

pub(crate) struct UnfocusedPacedSurface {
    /// the managed root surface whose tree receives the callbacks
    pub(crate) surface: WlSurface,
    /// the output its workspace names, absent for a shared hidden workspace
    pub(crate) output_name: Option<String>,
}

impl ShellState {
    pub(crate) fn render_unfocused_surfaces(
        &self,
        capture_demand: &[ViewId],
    ) -> Vec<UnfocusedPacedSurface> {
        self.views
            .iter()
            .filter(|view| self.view_is_paced_unfocused(view, capture_demand))
            .map(|view| UnfocusedPacedSurface {
                surface: view.root_surface().clone(),
                output_name: self
                    .desktop
                    .pacing_output_name_for_view(view.id())
                    .map(str::to_owned),
            })
            .collect()
    }

    fn view_is_paced_unfocused(&self, view: &View, capture_demand: &[ViewId]) -> bool {
        let appearance = view.appearance_decision();
        (appearance.render_unfocused()
            || (capture_demand.contains(&view.id())
                && !ScenePurpose::Capture(sweets_config::CaptureKind::Stream)
                    .blocks(appearance.block_out().from)))
            && self.desktop.is_mapped(view.id())
            && !self.desktop.is_minimized(view.id())
            && !self.view_is_drawn(view.id(), false)
    }
}
