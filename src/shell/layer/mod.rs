use smithay::{
    desktop::{LayerSurface, PopupKind, PopupManager},
    output::Output,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Rectangle},
    wayland::shell::{
        wlr_layer::{KeyboardInteractivity, Layer, LayerSurface as WlrLayerSurface},
        xdg::PopupSurface,
    },
};
use tracing::{debug, trace};

mod arrange;
mod focus;
mod lifecycle;
mod scene;

use crate::shell::PopupConstraint;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LayerId(u64);

struct LayerRecord {
    id: LayerId,
    surface: LayerSurface,
    requested_output: String,
    explicit_output: bool,
    resolved_output: Option<Output>,
    popup_roots: Vec<WlSurface>,
    in_map: bool,
    mapped: bool,
    layer: Layer,
    keyboard_interactivity: KeyboardInteractivity,
    geometry: Option<Rectangle<i32, Logical>>,
}

pub(crate) struct LayerScene {
    records: Vec<LayerRecord>,
    next_id: u64,
    on_demand_focus: Option<LayerId>,
}

#[derive(Default)]
pub(crate) struct LayerCommit {
    pub(crate) arranged: bool,
    pub(crate) membership_changed: bool,
    pub(crate) redraw: bool,
    pub(crate) root_unmapped: bool,
}

impl Default for LayerScene {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            next_id: 1,
            on_demand_focus: None,
        }
    }
}

impl LayerScene {
    pub(crate) fn add_popup(&mut self, parent: &WlrLayerSurface, popup: &PopupSurface) {
        let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.surface.layer_surface() == parent)
        else {
            debug!(
                surface = ?popup.wl_surface().id(),
                "ignored popup association for an unknown layer surface"
            );
            return;
        };
        if !record
            .popup_roots
            .iter()
            .any(|known| known == popup.wl_surface())
        {
            record.popup_roots.push(popup.wl_surface().clone());
        }
        trace!(
            layer = ?record.id,
            surface = ?popup.wl_surface().id(),
            "associated XDG popup with layer surface"
        );
    }

    pub(crate) fn remove_popup(&mut self, popup: &WlSurface) {
        for record in &mut self.records {
            record.popup_roots.retain(|known| known != popup);
        }
    }

    pub(crate) fn surface_output_assignments(&self) -> Vec<(WlSurface, Option<String>)> {
        let mut assignments = Vec::new();
        for record in &self.records {
            let output = record.resolved_output.as_ref().map(Output::name);
            assignments.push((record.surface.wl_surface().clone(), output.clone()));
            assignments.extend(
                PopupManager::popups_for_surface(record.surface.wl_surface())
                    .map(|(popup, _)| (popup.wl_surface().clone(), output.clone())),
            );
        }
        assignments
    }

    pub(crate) fn is_layer_root(&self, surface: &WlSurface) -> bool {
        self.records
            .iter()
            .any(|record| record.surface.wl_surface() == surface)
    }

    pub(crate) fn popup_grab_keyboard(
        &self,
        root: &WlSurface,
        selected_output: Option<&str>,
    ) -> Option<bool> {
        self.records
            .iter()
            .find(|record| {
                record.mapped
                    && record.surface.wl_surface() == root
                    && record.resolved_output.as_ref().map(Output::name).as_deref()
                        == selected_output
            })
            .map(|record| record.keyboard_interactivity != KeyboardInteractivity::None)
    }

    pub(crate) fn popup_constraint(&self, popup: &PopupSurface) -> Option<PopupConstraint> {
        scene::popup_constraint(self, popup)
    }

    pub(crate) fn popup_constraints(&self) -> Vec<(PopupSurface, PopupConstraint)> {
        self.records
            .iter()
            .filter(|record| record.mapped)
            .flat_map(|record| PopupManager::popups_for_surface(record.surface.wl_surface()))
            .filter_map(|(popup, _)| {
                let PopupKind::Xdg(popup) = popup else {
                    return None;
                };
                self.popup_constraint(&popup)
                    .map(|constraint| (popup, constraint))
            })
            .collect()
    }

    fn record_index_for_surface(&self, surface: &WlSurface) -> Option<usize> {
        let root = scene::root_surface(surface);
        self.records.iter().position(|record| {
            record.surface.wl_surface() == &root
                || PopupManager::popups_for_surface(record.surface.wl_surface())
                    .any(|(popup, _)| popup.wl_surface() == &root)
        })
    }

    fn layer_root_for_surface(&self, surface: &WlSurface) -> Option<WlSurface> {
        let root = scene::root_surface(surface);
        self.records.iter().find_map(|record| {
            (record.surface.wl_surface() == &root
                || PopupManager::popups_for_surface(record.surface.wl_surface())
                    .any(|(popup, _)| popup.wl_surface() == &root))
            .then(|| record.surface.wl_surface().clone())
        })
    }

    fn active_outputs(&self) -> Vec<Output> {
        let mut outputs = Vec::new();
        for record in &self.records {
            if let Some(output) = &record.resolved_output
                && !outputs.contains(output)
            {
                outputs.push(output.clone());
            }
        }
        outputs
    }
}
