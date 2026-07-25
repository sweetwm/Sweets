use smithay::{
    desktop::{PopupManager, WindowSurfaceType, utils::under_from_surface_tree},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle},
};

use super::ShellState;

#[derive(Clone)]
pub(crate) struct SceneSurface {
    pub(crate) surface: WlSurface,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) clip: Option<Rectangle<i32, Logical>>,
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
            if stacked
                .scene
                .clip
                .is_some_and(|clip| !clip.to_f64().contains(point))
            {
                return None;
            }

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
        self.desktop
            .stacking_top_to_bottom()
            .filter_map(|id| {
                let view = self.views.iter().find(|view| view.id() == id)?;
                let target = self.desktop.target(id)?;
                let root = view.surface().clone();
                let target_location = Point::from(target.location);
                let target_rect = Rectangle::new(target_location, target.size.into());
                let mut surfaces = PopupManager::popups_for_surface(&root)
                    .filter(|(popup, _)| self.popup_is_mapped(popup.wl_surface()))
                    .map(|(popup, offset)| StackedSurface {
                        scene: SceneSurface {
                            surface: popup.wl_surface().clone(),
                            location: target_location + offset - popup.geometry().loc,
                            clip: None,
                        },
                        focus_surface: root.clone(),
                    })
                    .collect::<Vec<_>>();
                surfaces.push(StackedSurface {
                    scene: SceneSurface {
                        surface: root.clone(),
                        location: view.surface_location(target),
                        clip: Some(target_rect),
                    },
                    focus_surface: root,
                });
                Some(surfaces)
            })
            .flatten()
            .collect()
    }
}
