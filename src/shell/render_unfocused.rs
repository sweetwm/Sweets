//! frame pacing contributed by `render_unfocused` window rules

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::{ShellState, View};

/// one surface the `render_unfocused` rule keeps paced while it is drawn nowhere
pub(crate) struct UnfocusedPacedSurface {
    /// the managed root surface whose tree receives the callbacks
    pub(crate) surface: WlSurface,
    /// the output its workspace names, absent for a shared hidden workspace
    pub(crate) output_name: Option<String>,
}

impl ShellState {
    /// every surface the rule currently paces, recomputed from live state
    pub(crate) fn render_unfocused_surfaces(&self) -> Vec<UnfocusedPacedSurface> {
        self.views
            .iter()
            .filter(|view| self.view_is_paced_unfocused(view))
            .map(|view| UnfocusedPacedSurface {
                surface: view.root_surface().clone(),
                output_name: self
                    .desktop
                    .pacing_output_name_for_view(view.id())
                    .map(str::to_owned),
            })
            .collect()
    }

    /// whether one view's `render_unfocused` rule is currently satisfied
    fn view_is_paced_unfocused(&self, view: &View) -> bool {
        view.appearance_decision().render_unfocused()
            && self.desktop.is_mapped(view.id())
            && !self.desktop.is_minimized(view.id())
            && !self.view_is_drawn(view.id(), false)
    }
}
