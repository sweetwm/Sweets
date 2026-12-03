use smithay::{
    desktop::{WindowSurfaceType, utils::under_from_surface_tree},
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point, Rectangle},
};

use crate::{
    layout::LayoutRect,
    shell::{
        KeyboardFocusChange, PointerTarget, SceneSurface, SceneViewImage, ShellState,
        SurfaceDamagePolicy, SurfaceOutputAssignment, view::committed_surface_geometry,
    },
};

use super::{MAX_UNMANAGED_X11_WINDOWS, UnmanagedX11, X11WindowId};

impl ShellState {
    pub(in crate::shell) fn unmanaged_x11_owner(
        &self,
        surface: &WlSurface,
    ) -> Option<crate::desktop::ViewId> {
        let mut window = self
            .unmanaged_x11
            .iter()
            .find(|window| window.root.as_ref() == Some(surface))?;
        for _ in 0..MAX_UNMANAGED_X11_WINDOWS {
            let parent = window.surface.is_transient_for()?;
            if let Some(view) = self
                .views
                .iter()
                .find(|view| view.x11_window_id() == Some(parent))
            {
                return Some(view.id());
            }
            window = self
                .unmanaged_x11
                .iter()
                .find(|window| window.id.raw() == parent)?;
        }
        None
    }

    pub(crate) fn unmanaged_x11_root(&self, id: X11WindowId) -> Option<WlSurface> {
        self.unmanaged_x11
            .iter()
            .find(|window| window.id == id && self.unmanaged_x11_visible(window.id, 0))
            .and_then(|window| window.root.clone())
    }

    pub(crate) fn focus_unmanaged_x11(&mut self, id: X11WindowId) -> Option<KeyboardFocusChange> {
        let focusable = self
            .unmanaged_x11
            .iter()
            .find(|window| window.id == id)
            .is_some_and(|window| {
                super::super::X11FocusIntent::from_icccm(
                    window.surface.input_model(),
                    window.surface.window_type(),
                )
                .accepts_explicit_focus()
            })
            && self.unmanaged_x11_visible(id, 0);
        if !focusable {
            return self.deliver_keyboard_focus();
        }
        self.unmanaged_focus.retain(|focused| *focused != id);
        self.unmanaged_focus.push(id);
        self.deliver_keyboard_focus()
    }

    pub(crate) fn clear_unmanaged_x11_focus(&mut self) {
        self.unmanaged_focus.clear();
    }

    pub(crate) fn unmanaged_x11_keyboard_focus(&self) -> Option<WlSurface> {
        self.unmanaged_focus
            .iter()
            .rev()
            .find_map(|id| self.unmanaged_x11_root(*id))
    }

    pub(crate) fn unmanaged_x11_contains_surface(&self, surface: &WlSurface) -> bool {
        self.unmanaged_x11_scene_surfaces()
            .iter()
            .any(|visible| &visible.surface == surface)
    }

    pub(crate) fn unmanaged_x11_scene_surfaces(&self) -> Vec<SceneSurface> {
        self.unmanaged_x11_scene_surfaces_for(crate::capture::ScenePurpose::Display)
    }

    /// override-redirect surfaces for one scene purpose
    pub(crate) fn unmanaged_x11_scene_surfaces_for(
        &self,
        purpose: crate::capture::ScenePurpose,
    ) -> Vec<SceneSurface> {
        self.unmanaged_x11
            .iter()
            .filter(|window| self.unmanaged_x11_visible(window.id, 0))
            .filter(|window| !purpose.blocks(self.unmanaged_x11_block_out_from(window.id, 0)))
            .filter_map(|window| self.unmanaged_scene_surface(window))
            .collect()
    }

    pub(crate) fn unmanaged_x11_under(&self, point: Point<f64, Logical>) -> Option<PointerTarget> {
        self.unmanaged_x11_under_matching(point, |_| true)
    }

    pub(in crate::shell) fn special_unmanaged_x11_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<PointerTarget> {
        self.unmanaged_x11_under_matching(point, |root| {
            self.unmanaged_x11_owner(root)
                .is_some_and(|id| self.presented_is_special(id))
        })
    }

    fn unmanaged_x11_under_matching(
        &self,
        point: Point<f64, Logical>,
        include: impl Fn(&WlSurface) -> bool,
    ) -> Option<PointerTarget> {
        self.unmanaged_x11
            .iter()
            .filter(|window| self.unmanaged_x11_visible(window.id, 0))
            .find_map(|window| {
                let root = window.root.as_ref()?;
                if !include(root) {
                    return None;
                }
                let geometry = window.geometry;
                if !geometry.to_f64().contains(point) {
                    return None;
                }
                let location = unmanaged_surface_location(root, geometry);
                under_from_surface_tree(root, point, location, WindowSurfaceType::ALL).map(
                    |(surface, location)| PointerTarget {
                        surface: Some(surface),
                        location: location.to_f64(),
                        focus_surface: root.clone(),
                        resize_edge: None,
                        tab: None,
                    },
                )
            })
    }

    pub(crate) fn unmanaged_x11_output_assignments(&self) -> Vec<SurfaceOutputAssignment> {
        let mut surfaces = self.unmanaged_x11_scene_surfaces();
        self.project_unmanaged_surfaces(self.presented_overview().as_ref(), &mut surfaces);
        surfaces
            .into_iter()
            .filter_map(|surface| {
                let geometry = layout_rect(surface.visibility?);
                let (outputs, preferred) = if surface.exclusive_output {
                    (vec![surface.output_name.clone()], Some(surface.output_name))
                } else {
                    (
                        self.desktop.output_names_intersecting(geometry),
                        self.desktop.preferred_output_intersecting(geometry),
                    )
                };
                Some(SurfaceOutputAssignment::new(
                    surface.surface,
                    outputs,
                    preferred,
                ))
            })
            .collect()
    }

    fn unmanaged_scene_surface(&self, window: &UnmanagedX11) -> Option<SceneSurface> {
        let root = window.root.clone()?;
        let output_name = self
            .desktop
            .preferred_output_intersecting(layout_rect(window.geometry))?;
        Some(SceneSurface {
            snapshot_opacity: None,
            surface: root.clone(),
            location: unmanaged_surface_location(&root, window.geometry),
            clip: None,
            visibility: Some(window.geometry),
            output_name,
            image: SceneViewImage::Unrelated,
            damage_policy: SurfaceDamagePolicy::FullOnFractionalScale,
            rounding: None,
            border_ring: None,
            opacity: 1.0,
            protocol_blur: None,
            optimized_blur_source: false,
            exclusive_output: false,
            special: self
                .unmanaged_x11_owner(&root)
                .is_some_and(|id| self.presented_is_special(id)),
        })
    }

    /// whether any override-redirect window is blocked in this scene
    pub(crate) fn any_unmanaged_x11_blocked(&self, purpose: crate::capture::ScenePurpose) -> bool {
        purpose.may_block()
            && self.unmanaged_x11.iter().any(|window| {
                self.unmanaged_x11_visible(window.id, 0)
                    && purpose.blocks(self.unmanaged_x11_block_out_from(window.id, 0))
            })
    }

    /// which capture paths replace one override-redirect window, resolved from
    /// the managed window it ultimately belongs to
    pub(crate) fn unmanaged_x11_block_out_from(
        &self,
        id: X11WindowId,
        depth: usize,
    ) -> sweets_config::BlockOutFrom {
        if depth >= MAX_UNMANAGED_X11_WINDOWS {
            return sweets_config::BlockOutFrom::None;
        }
        let Some(window) = self.unmanaged_x11.iter().find(|window| window.id == id) else {
            return sweets_config::BlockOutFrom::None;
        };
        let Some(parent) = window.surface.is_transient_for().map(X11WindowId::new) else {
            return sweets_config::BlockOutFrom::None;
        };
        if let Some(view) = self
            .views
            .iter()
            .find(|view| view.x11_window_id() == Some(parent.raw()))
        {
            return self.view_block_out(view.id()).from;
        }
        self.unmanaged_x11_block_out_from(parent, depth + 1)
    }

    fn unmanaged_x11_visible(&self, id: X11WindowId, depth: usize) -> bool {
        if depth >= MAX_UNMANAGED_X11_WINDOWS {
            return false;
        }
        let Some(window) = self.unmanaged_x11.iter().find(|window| window.id == id) else {
            return false;
        };
        if !window.mapped
            || window.awaiting_reposition
            || window.root.as_ref().is_none_or(|root| !root.is_alive())
        {
            return false;
        }
        let Some(parent) = window.surface.is_transient_for().map(X11WindowId::new) else {
            return true;
        };
        if let Some(view) = self
            .views
            .iter()
            .find(|view| view.x11_window_id() == Some(parent.raw()))
        {
            return self.presentation_order().any(|id| id == view.id());
        }
        self.unmanaged_x11_visible(parent, depth + 1)
    }
}

pub(super) fn layout_rect(geometry: Rectangle<i32, Logical>) -> LayoutRect {
    LayoutRect::new(
        (geometry.loc.x, geometry.loc.y),
        (geometry.size.w, geometry.size.h),
    )
}

fn unmanaged_surface_location(
    root: &WlSurface,
    geometry: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    geometry.loc - committed_surface_geometry(root).loc
}
