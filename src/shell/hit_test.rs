use smithay::{
    desktop::{PopupManager, WindowSurfaceType, utils::under_from_surface_tree},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};

use super::ShellState;

#[derive(Clone)]
pub(crate) struct SceneSurface {
    pub(crate) surface: WlSurface,
    pub(crate) location: Point<i32, Logical>,
}

pub(crate) struct PointerTarget {
    pub(crate) surface: WlSurface,
    pub(crate) location: Point<f64, Logical>,
    pub(crate) focus_surface: WlSurface,
}

struct StackedSurface {
    scene: SceneSurface,
    focus_surface: WlSurface,
}

impl ShellState {
    pub(crate) fn scene_surfaces(&self) -> Vec<SceneSurface> {
        self.stacked_surfaces()
            .into_iter()
            .map(|stacked| stacked.scene)
            .collect()
    }

    pub(crate) fn surface_under(&self, point: Point<f64, Logical>) -> Option<PointerTarget> {
        self.stacked_surfaces().into_iter().find_map(|stacked| {
            under_from_surface_tree(
                &stacked.scene.surface,
                point,
                stacked.scene.location,
                WindowSurfaceType::ALL,
            )
            .map(|(surface, location)| PointerTarget {
                surface,
                location: location.to_f64(),
                focus_surface: stacked.focus_surface,
            })
        })
    }

    fn stacked_surfaces(&self) -> Vec<StackedSurface> {
        self.views
            .iter()
            .rev()
            .filter(|view| view.is_mapped())
            .flat_map(|view| {
                let root = view.surface().clone();
                let window_location = view.window_geometry_location();
                let mut surfaces = PopupManager::popups_for_surface(&root)
                    .filter(|(popup, _)| self.popup_is_mapped(popup.wl_surface()))
                    .map(|(popup, offset)| {
                        let location = window_location + offset - popup.geometry().loc;
                        StackedSurface {
                            scene: SceneSurface {
                                surface: popup.wl_surface().clone(),
                                location,
                            },
                            focus_surface: root.clone(),
                        }
                    })
                    .collect::<Vec<_>>();
                surfaces.push(StackedSurface {
                    scene: SceneSurface {
                        surface: root.clone(),
                        location: (0, 0).into(),
                    },
                    focus_surface: root,
                });
                surfaces
            })
            .collect()
    }
}
