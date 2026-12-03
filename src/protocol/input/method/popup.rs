use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    desktop::{
        WindowSurfaceType,
        utils::{bbox_from_surface_tree, under_from_surface_tree},
    },
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point, Rectangle, Size},
    wayland::input_method::{InputMethodHandler, PopupSurface},
};
use tracing::{debug, trace};

use crate::shell::{PointerTarget, SceneElement, SceneSurface, SceneViewImage};

use super::super::State;

pub(in crate::protocol) struct ImePopup {
    pub(in crate::protocol) surface: PopupSurface,
    mapped: bool,
}

impl State {
    pub(in crate::protocol) fn prune_input_method_popup(&mut self) {
        let retained = self
            .input_method
            .popup
            .as_ref()
            .filter(|popup| popup.surface.alive())
            .and_then(|popup| popup.surface.get_parent())
            .is_some_and(|parent| self.input_method_parent_geometry(&parent.surface).is_some());
        if !retained {
            self.clear_input_method_popup();
        }
    }

    pub(in crate::protocol) fn handle_input_method_popup_commit(
        &mut self,
        surface: &WlSurface,
    ) -> bool {
        let Some(popup) = self.input_method.popup.as_mut() else {
            return false;
        };
        if popup.surface.wl_surface() != surface {
            return false;
        }
        let mapped =
            with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false);
        let changed = popup.mapped != mapped;
        popup.mapped = mapped;
        self.redraw_requested = true;
        changed
    }

    pub(in crate::protocol) fn remove_input_method_popup_surface(
        &mut self,
        surface: &WlSurface,
    ) -> bool {
        let matches = self
            .input_method
            .popup
            .as_ref()
            .is_some_and(|popup| popup.surface.wl_surface() == surface);
        if matches {
            self.clear_input_method_popup();
        }
        matches
    }

    pub(in crate::protocol) fn input_method_scene_surface(&self) -> Option<SceneSurface> {
        let placement = self.input_method_popup_placement()?;
        Some(SceneSurface {
            snapshot_opacity: None,
            surface: placement.surface,
            location: placement.root_location,
            clip: Some(placement.output_bounds),
            visibility: None,
            output_name: placement.output_name,
            image: SceneViewImage::Unrelated,
            damage_policy: Default::default(),
            rounding: None,
            border_ring: None,
            opacity: 1.0,
            protocol_blur: None,
            optimized_blur_source: false,
            exclusive_output: false,
            special: false,
        })
    }

    pub(in crate::protocol) fn input_method_scene_elements(
        &self,
        purpose: crate::capture::ScenePurpose,
    ) -> Vec<SceneElement> {
        if purpose.may_block()
            && let Some(parent) = self
                .input_method
                .popup
                .as_ref()
                .and_then(|popup| popup.surface.get_parent())
            && (self
                .shell
                .keyboard_focus_view(&parent.surface)
                .is_some_and(|id| self.shell.preview_is_blocked(id, purpose))
                || self.layers.capture_blocks_surface(&parent.surface, purpose))
        {
            return Vec::new();
        }
        self.input_method_scene_surface()
            .map(SceneElement::Surface)
            .into_iter()
            .collect()
    }

    pub(in crate::protocol) fn input_method_surface_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<PointerTarget> {
        let placement = self.input_method_popup_placement()?;
        if !placement.output_bounds.to_f64().contains(point) {
            return None;
        }
        under_from_surface_tree(
            &placement.surface,
            point,
            placement.root_location,
            WindowSurfaceType::ALL,
        )
        .map(|(surface, location)| PointerTarget {
            surface: Some(surface),
            location: location.to_f64(),
            focus_surface: placement.parent,
            resize_edge: None,
            tab: None,
        })
    }

    pub(in crate::protocol) fn input_method_surface_is_visible(&self, surface: &WlSurface) -> bool {
        self.input_method_popup_placement()
            .is_some_and(|placement| {
                crate::protocol::surface_state::surface_tree_contains(&placement.surface, surface)
            })
    }

    pub(in crate::protocol) fn input_method_surface_assignment(
        &self,
    ) -> Option<(WlSurface, Option<String>)> {
        let placement = self.input_method_popup_placement()?;
        Some((placement.surface, Some(placement.output_name)))
    }

    fn input_method_popup_placement(&self) -> Option<ImePopupPlacement> {
        if self.input_method.suspensions.suspended() || self.is_session_locked() {
            return None;
        }
        let popup = self
            .input_method
            .popup
            .as_ref()
            .filter(|popup| popup.mapped && popup.surface.alive())?;
        let parent = popup.surface.get_parent()?;
        let (parent_geometry, output_name) = self.input_method_parent_geometry(&parent.surface)?;
        let output = self
            .outputs
            .iter()
            .find(|output| output.output.name() == output_name)?;
        let output_bounds = Rectangle::new(output.output.current_location(), output.size);
        let bbox = bbox_from_surface_tree(
            popup.surface.wl_surface(),
            Point::<i32, Logical>::from((0, 0)),
        );
        if bbox.size.w <= 0 || bbox.size.h <= 0 {
            return None;
        }
        let cursor = popup.surface.text_input_rectangle();
        let cursor = Rectangle::new(
            parent_geometry.loc + cursor.loc,
            (cursor.size.w.max(0), cursor.size.h.max(0)).into(),
        );
        let window_location = candidate_popup_location(output_bounds, cursor, bbox.size);
        popup
            .surface
            .set_location(window_location - parent_geometry.loc);
        Some(ImePopupPlacement {
            surface: popup.surface.wl_surface().clone(),
            parent: parent.surface.clone(),
            root_location: window_location - bbox.loc,
            output_bounds,
            output_name,
        })
    }

    fn input_method_parent_geometry(
        &self,
        parent: &WlSurface,
    ) -> Option<(Rectangle<i32, Logical>, String)> {
        self.shell
            .input_method_parent_geometry(parent)
            .or_else(|| self.layers.input_method_parent_geometry(parent))
    }
}

struct ImePopupPlacement {
    surface: WlSurface,
    parent: WlSurface,
    root_location: Point<i32, Logical>,
    output_bounds: Rectangle<i32, Logical>,
    output_name: String,
}

impl InputMethodHandler for State {
    fn new_popup(&mut self, surface: PopupSurface) {
        if self.input_method.suspensions.suspended() || self.is_session_locked() {
            return;
        }
        if let Some(previous) = self.input_method.popup.replace(ImePopup {
            surface: surface.clone(),
            mapped: false,
        }) {
            self.leave_surface_outputs(previous.surface.wl_surface());
        }
        debug!(surface = ?surface.wl_surface().id(), "tracked input-method candidate popup");
        self.sync_surface_output_membership();
        self.redraw_requested = true;
    }

    fn dismiss_popup(&mut self, surface: PopupSurface) {
        if self.remove_input_method_popup_surface(surface.wl_surface()) {
            debug!(surface = ?surface.wl_surface().id(), "dismissed input-method candidate popup");
            self.repair_pointer();
        }
    }

    fn popup_repositioned(&mut self, surface: PopupSurface) {
        if self
            .input_method
            .popup
            .as_ref()
            .is_some_and(|popup| popup.surface == surface)
        {
            trace!(surface = ?surface.wl_surface().id(), "repositioned input-method candidate popup");
            self.sync_surface_output_membership();
            self.repair_pointer();
            self.redraw_requested = true;
        }
    }

    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
        self.input_method_parent_geometry(parent)
            .map(|(geometry, _)| geometry)
            .unwrap_or_default()
    }
}

fn candidate_popup_location(
    bounds: Rectangle<i32, Logical>,
    cursor: Rectangle<i32, Logical>,
    popup: Size<i32, Logical>,
) -> Point<i32, Logical> {
    let max_x = bounds
        .loc
        .x
        .saturating_add(bounds.size.w)
        .saturating_sub(popup.w)
        .max(bounds.loc.x);
    let x = cursor.loc.x.clamp(bounds.loc.x, max_x);
    let max_y = bounds
        .loc
        .y
        .saturating_add(bounds.size.h)
        .saturating_sub(popup.h)
        .max(bounds.loc.y);
    let below = cursor.loc.y.saturating_add(cursor.size.h);
    let above = cursor.loc.y.saturating_sub(popup.h);
    let y = if below <= max_y {
        below
    } else if above >= bounds.loc.y {
        above
    } else {
        below.clamp(bounds.loc.y, max_y)
    };
    (x, y).into()
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Rectangle, Size};

    use super::candidate_popup_location;

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (width, height).into())
    }

    #[test]
    fn candidate_popup_flips_and_clamps_to_owning_output() {
        let bounds = rect(100, 50, 800, 600);
        let popup: Size<i32, Logical> = (240, 120).into();

        assert_eq!(
            candidate_popup_location(bounds, rect(180, 100, 10, 20), popup),
            (180, 120).into()
        );
        assert_eq!(
            candidate_popup_location(bounds, rect(870, 620, 10, 20), popup),
            (660, 500).into()
        );
        assert_eq!(
            candidate_popup_location(bounds, rect(80, 40, 10, 20), (900, 700).into()),
            (100, 50).into()
        );
    }
}
