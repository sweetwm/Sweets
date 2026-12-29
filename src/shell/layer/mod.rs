use std::sync::Arc;

use smithay::{
    backend::renderer::{element::Id, utils::CommitCounter},
    desktop::{LayerSurface, PopupKind, PopupManager},
    output::Output,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Rectangle},
    wayland::shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerSurface as WlrLayerSurface},
        xdg::PopupSurface,
    },
};
use tracing::{debug, trace};

mod arrange;
mod focus;
mod lifecycle;
mod scene;
mod transition;

pub(in crate::shell) use scene::root_surface;
pub(crate) use transition::LayerAnimationRefusal;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum LayerScenePart {
    #[default]
    All,
    Roots,
    Popups,
}

impl LayerScenePart {
    pub(crate) const fn includes_roots(self) -> bool {
        !matches!(self, Self::Popups)
    }

    pub(crate) const fn includes_popups(self) -> bool {
        !matches!(self, Self::Roots)
    }
}

use crate::shell::{PopupConstraint, SceneBlur, SurfaceOutputAssignment};
use sweets_config::{
    LayerAppearance, LayerIdentity, LayerKind, LayerRule, resolve_layer_appearance,
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct LayerId(u64);

impl LayerId {
    pub(crate) const fn number(self) -> u64 {
        self.0
    }
}

struct LayerRecord {
    id: LayerId,
    surface: LayerSurface,
    requested_output: String,
    explicit_output: bool,
    resolved_output: Option<Output>,
    popup_roots: Vec<WlSurface>,
    in_map: bool,
    map_order: u64,
    mapped: bool,
    layer: Layer,
    keyboard_interactivity: KeyboardInteractivity,
    anchor: Anchor,
    geometry: Option<Rectangle<i32, Logical>>,
    identity: LayerIdentity,
    appearance: LayerAppearance,
    appearance_epoch: u64,
    blur_id: Id,
    blur_commit: CommitCounter,
    blur_parameters: Option<LayerBlurParameters>,
    shadow_id: Id,
    shadow_commit: CommitCounter,
    shadow_parameters: Option<LayerShadowParameters>,
    block_out_id: Id,
    open: Option<transition::LayerOpenTransition>,
    presented_blur: Option<SceneBlur>,
    presented_shadow: Option<crate::shell::SceneBorder>,
    presented_dim: Option<crate::shell::SceneDimAround>,
}

impl LayerRecord {
    const fn id(&self) -> LayerId {
        self.id
    }

    fn animation_rule(
        &self,
        family: sweets_config::LayerAnimationFamily,
    ) -> Result<sweets_config::LayerAnimationOverride, transition::LayerAnimationRefusal> {
        use transition::LayerAnimationRefusal;
        let rule = self.appearance.animation(family);
        if rule.enabled() == Some(false) {
            return Err(LayerAnimationRefusal::Rule);
        }
        if !matches!(self.layer, Layer::Top | Layer::Overlay) {
            return Err(LayerAnimationRefusal::Layer);
        }
        if rule
            .duration()
            .is_some_and(sweets_config::AnimationDuration::is_zero)
        {
            return Err(LayerAnimationRefusal::ZeroDuration);
        }
        Ok(rule)
    }
}

pub(crate) struct LayerScene {
    records: Vec<LayerRecord>,
    next_id: u64,
    map_order: u64,
    on_demand_focus: Option<LayerId>,
    rules: Arc<[LayerRule]>,
    /// closes in flight. They outlive their records, which is the whole reason
    /// they are held here rather than on one
    closing: Vec<transition::LayerCloseTransition>,
    /// closes captured this turn and not yet armed with a generation
    pending_closes: Vec<transition::PendingLayerClose>,
    close_spec: Option<sweets_config::LayerAnimationSpec>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LayerBlurParameters {
    mode: sweets_config::BlurMode,
    strength: sweets_config::BlurStrength,
    finish: sweets_config::BlurFinish,
    opacity: sweets_config::ViewOpacity,
    blur_ignore_alpha: Option<sweets_config::BlurIgnoreAlpha>,
    radius: sweets_config::CornerRadius,
}

/// everything about a layer shadow that changes how it is painted. Where it is
/// drawn is the element's own geometry, which the damage tracker follows
#[derive(Clone, Copy, Debug, PartialEq)]
struct LayerShadowParameters {
    radius: sweets_config::CornerRadius,
    hole_radius: sweets_config::CornerRadius,
    reach: i32,
    power: u8,
    fill: crate::shell::BorderFill,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct LayerAppearanceUpdate {
    pub(crate) effective_changed: bool,
    pub(crate) visible_changed: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct LayerShellSnapshot {
    pub(crate) id: u64,
    pub(crate) namespace: String,
    pub(crate) layer: LayerKind,
    pub(crate) mapped: bool,
    pub(crate) requested_output: String,
    pub(crate) explicit_output: bool,
    pub(crate) output: Option<String>,
    pub(crate) geometry: Option<Rectangle<i32, Logical>>,
    pub(crate) keyboard_interactivity: KeyboardInteractivity,
    pub(crate) appearance: LayerAppearance,
    pub(crate) client_blur_requested: bool,
}

#[derive(Default)]
pub(crate) struct LayerCommit {
    pub(crate) arranged: bool,
    pub(crate) membership_changed: bool,
    pub(crate) redraw: bool,
    pub(crate) root_mapped: bool,
    pub(crate) root_unmapped: bool,
    pub(crate) lost_keyboard_interactivity: bool,
}

impl Default for LayerScene {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            next_id: 1,
            map_order: 0,
            on_demand_focus: None,
            rules: Arc::from([]),
            closing: Vec::new(),
            pending_closes: Vec::new(),
            close_spec: None,
        }
    }
}

impl LayerScene {
    pub(crate) fn with_close_animation(
        rules: &[LayerRule],
        close_spec: Option<sweets_config::LayerAnimationSpec>,
    ) -> Self {
        Self {
            rules: rules.into(),
            close_spec,
            ..Self::default()
        }
    }

    pub(crate) fn replace_rules(&mut self, rules: &[LayerRule]) -> LayerAppearanceUpdate {
        let next: Arc<[LayerRule]> = rules.into();
        let mut update = LayerAppearanceUpdate::default();
        for record in &mut self.records {
            let appearance = resolve_layer_appearance(&next, &record.identity);
            if appearance == record.appearance {
                continue;
            }
            update.effective_changed = true;
            if !record.appearance.draws_identically(appearance) {
                update.visible_changed |= record.mapped;
                record.appearance_epoch = record.appearance_epoch.wrapping_add(1);
            }
            record.appearance = appearance;
            debug!(
                layer = ?record.id,
                namespace = record.identity.namespace(),
                current_layer = record.identity.layer().name(),
                opacity = appearance.opacity().value(),
                popup_opacity = appearance.popups().opacity().value(),
                popup_blur = ?appearance.popups().blur(),
                popup_blur_mode = ?appearance.popups().blur_mode(),
                popup_corner_radius = ?appearance.popups().corner_radius(),
                block_out_from = appearance.block_out_from().as_str(),
                dim_around = ?appearance.dim_around().color(),
                blur = ?appearance.blur(),
                blur_mode = ?appearance.blur_mode(),
                blur_ignore_alpha = ?appearance.blur_ignore_alpha().map(|value| value.value()),
                "updated live layer appearance"
            );
        }
        self.rules = next;
        update
    }

    /// installs the close animation, or `None` when nothing can animate one
    pub(crate) fn replace_close_animation(
        &mut self,
        spec: Option<sweets_config::LayerAnimationSpec>,
    ) -> bool {
        if self.close_spec == spec {
            return false;
        }
        self.close_spec = spec;
        spec.is_none() && self.settle_close_transitions()
    }

    pub(crate) fn has_visible_forced_blur(&self) -> bool {
        self.records.iter().any(|record| {
            record.mapped
                && (record.appearance.blur() == Some(true)
                    || record.appearance.popups().blur() == Some(true))
        })
    }

    pub(crate) fn snapshots(&self) -> Vec<LayerShellSnapshot> {
        self.records
            .iter()
            .map(|record| LayerShellSnapshot {
                id: record.id.number(),
                namespace: record.identity.namespace().to_owned(),
                layer: record.identity.layer(),
                mapped: record.mapped,
                requested_output: record.requested_output.clone(),
                explicit_output: record.explicit_output,
                output: record.resolved_output.as_ref().map(Output::name),
                geometry: record.geometry,
                keyboard_interactivity: record.keyboard_interactivity,
                appearance: record.appearance,
                client_blur_requested: crate::protocol::surface_tree_has_blur(
                    record.surface.wl_surface(),
                ),
            })
            .collect()
    }

    fn resolve_record_appearance(&mut self, index: usize) -> bool {
        let next = resolve_layer_appearance(&self.rules, &self.records[index].identity);
        if next == self.records[index].appearance {
            return false;
        }
        self.records[index].appearance = next;
        self.records[index].appearance_epoch = self.records[index].appearance_epoch.wrapping_add(1);
        trace!(
            layer = ?self.records[index].id,
            namespace = self.records[index].identity.namespace(),
            current_layer = self.records[index].identity.layer().name(),
            opacity = next.opacity().value(),
            popup_opacity = next.popups().opacity().value(),
            popup_blur = ?next.popups().blur(),
            popup_blur_mode = ?next.popups().blur_mode(),
            popup_corner_radius = ?next.popups().corner_radius(),
            blur = ?next.blur(),
            blur_mode = ?next.blur_mode(),
            blur_ignore_alpha = ?next.blur_ignore_alpha().map(|value| value.value()),
            "re-resolved layer appearance after identity change"
        );
        true
    }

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

    pub(crate) fn surface_output_assignments(&self) -> Vec<SurfaceOutputAssignment> {
        let mut assignments = Vec::new();
        for record in &self.records {
            let output = record.resolved_output.as_ref().map(Output::name);
            let mut root = SurfaceOutputAssignment::new(
                record.surface.wl_surface().clone(),
                output.iter().cloned().collect(),
                output.clone(),
            );
            root.includes_subsurfaces = record.in_map;
            assignments.push(root);
            assignments.extend(
                PopupManager::popups_for_surface(record.surface.wl_surface()).map(|(popup, _)| {
                    let surface = popup.wl_surface();
                    let mut assignment = SurfaceOutputAssignment::new(
                        surface.clone(),
                        output
                            .iter()
                            .filter(|_| record.mapped && lifecycle::surface_is_mapped(surface))
                            .cloned()
                            .collect(),
                        output.clone(),
                    );
                    assignment.includes_subsurfaces = true;
                    assignment
                }),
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
        let root = root_surface(surface);
        self.records.iter().position(|record| {
            record.surface.wl_surface() == &root
                || PopupManager::popups_for_surface(record.surface.wl_surface())
                    .any(|(popup, _)| popup.wl_surface() == &root)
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

fn config_layer(layer: Layer) -> LayerKind {
    match layer {
        Layer::Background => LayerKind::Background,
        Layer::Bottom => LayerKind::Bottom,
        Layer::Top => LayerKind::Top,
        Layer::Overlay => LayerKind::Overlay,
    }
}
