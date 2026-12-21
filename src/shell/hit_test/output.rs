use smithay::{
    desktop::utils::with_surfaces_surface_tree,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
};

use crate::shell::ShellState;

pub(crate) struct SurfaceOutputAssignment {
    pub(crate) surface: WlSurface,
    pub(crate) entered: Vec<String>,
    pub(crate) preferred: Option<String>,
    pub(crate) includes_subsurfaces: bool,
}

impl SurfaceOutputAssignment {
    pub(crate) fn new(surface: WlSurface, entered: Vec<String>, preferred: Option<String>) -> Self {
        Self {
            surface,
            entered,
            preferred,
            includes_subsurfaces: false,
        }
    }

    pub(crate) fn for_each_surface(&self, mut visit: impl FnMut(&WlSurface)) {
        if self.includes_subsurfaces {
            with_surfaces_surface_tree(&self.surface, |surface, _| visit(surface));
        } else {
            visit(&self.surface);
        }
    }
}

impl ShellState {
    pub(crate) fn surface_output_assignments(&self) -> Vec<SurfaceOutputAssignment> {
        let mut assignments = self
            .views
            .iter()
            .filter(|view| self.desktop.is_mapped(view.id()))
            .map(|view| {
                let preferred = (!self.desktop.is_minimized(view.id()))
                    .then(|| {
                        self.desktop
                            .output_name_for_view(view.id())
                            .map(str::to_owned)
                    })
                    .flatten();
                SurfaceOutputAssignment::new(
                    view.root_surface().clone(),
                    preferred.clone().into_iter().collect(),
                    preferred,
                )
            })
            .collect::<Vec<_>>();
        assignments.extend(
            self.popups
                .iter()
                .filter(|popup| popup.mapped)
                .map(|popup| {
                    let root = self
                        .popup_root_view(popup.surface.wl_surface())
                        .filter(|view| !self.desktop.is_minimized(*view));
                    let preferred = root
                        .and_then(|view| self.desktop.output_name_for_view(view))
                        .map(str::to_owned);
                    SurfaceOutputAssignment::new(
                        popup.surface.wl_surface().clone(),
                        preferred.clone().into_iter().collect(),
                        preferred,
                    )
                }),
        );
        assignments.extend(self.unmanaged_x11_output_assignments());
        let surfaces = self.scene_surfaces();
        let outputs = self.overview_outputs();
        for assignment in &mut assignments {
            assignment.entered = outputs
                .iter()
                .filter_map(|(name, bounds, _)| {
                    let geometry =
                        smithay::utils::Rectangle::new(bounds.location.into(), bounds.size.into());
                    surfaces
                        .iter()
                        .any(|surface| {
                            surface.surface == assignment.surface
                                && surface.visible_on_output(name, geometry)
                        })
                        .then(|| (*name).to_owned())
                })
                .collect();
        }
        assignments
    }
}
