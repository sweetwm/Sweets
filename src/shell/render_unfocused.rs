//! frame pacing for windows drawn on no output

use std::cell::OnceCell;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::{
    capture::ScenePurpose,
    desktop::{ViewId, XdgMembership},
};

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
        needs_unfocused_frames(view, capture_demand)
            && self.desktop.is_mapped(view.id())
            && !self.desktop.is_minimized(view.id())
            && !self.view_is_drawn(view.id(), false)
    }

    pub(crate) fn refresh_xdg_suspension(&mut self, capture_demand: &[ViewId]) {
        let groups = self.desktop.group_memberships();
        let drawn = OnceCell::new();
        for index in 0..self.views.len() {
            let view = &self.views[index];
            let id = view.id();
            if view.is_x11() {
                continue;
            }
            let Some(membership) = self.desktop.xdg_membership(id, &groups) else {
                continue;
            };
            let visible = || membership == XdgMembership::OffOutput && self.desktop.is_visible(id);
            let suspended = membership != XdgMembership::Shown
                && (self.desktop.is_minimized(id) || !needs_unfocused_frames(view, capture_demand))
                && !self.held_presentation_contains(id)
                && self.workspace_preview_target(id).is_none()
                && !self.view_is_drawn_when(id, true, &drawn, visible)
                && !self.view_is_drawn_when(id, false, &drawn, visible);
            self.views[index].set_xdg_suspended(suspended);
        }
    }
}

fn needs_unfocused_frames(view: &View, capture_demand: &[ViewId]) -> bool {
    let appearance = view.appearance_decision();
    appearance.render_unfocused()
        || (capture_demand.contains(&view.id())
            && !ScenePurpose::Capture(sweets_config::CaptureKind::Stream)
                .blocks(appearance.block_out().from))
}
