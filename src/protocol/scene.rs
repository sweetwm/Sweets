use std::cell::OnceCell;

use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle, SERIAL_COUNTER},
    wayland::shell::wlr_layer::Layer,
};
use tracing::debug;

use super::input::KeyboardFocusTarget;
use super::surface_state::surface_tree_contains;
use crate::capture::ScenePurpose;
use crate::shell::{
    KeyboardFocusChange, LayerScenePart, PointerTarget, SceneElement, SceneSurface,
    SurfaceOutputAssignment,
};

use super::State;

impl State {
    pub(crate) fn special_workspace_visible(&self) -> bool {
        self.shell.special_workspace_visible()
    }

    pub(crate) fn special_workspace_output_name(&self) -> Option<&str> {
        self.shell.special_workspace_output_name()
    }

    pub(crate) fn special_workspaces(
        &self,
    ) -> Vec<(
        sweets_config::SpecialName,
        Option<&str>,
        Vec<crate::desktop::ViewId>,
    )> {
        self.shell.special_workspaces()
    }

    pub(crate) fn fullscreen_tearing_candidate(
        &self,
        output: &str,
        rules: &[sweets_config::WindowRule],
    ) -> Option<crate::rendering::TearingCandidate> {
        self.shell.fullscreen_tearing_candidate(output, rules)
    }

    pub(crate) fn fullscreen_tearing_fifo(
        &self,
        output: &smithay::output::Output,
        candidate: &crate::rendering::TearingCandidate,
    ) -> bool {
        use smithay::{
            desktop::utils::with_surfaces_surface_tree, wayland::fifo::FifoBarrierCachedState,
        };
        let mut fifo = self.has_fifo_barrier_for_output(output);
        with_surfaces_surface_tree(&candidate.root, |_, states| {
            fifo |= states.cached_state.has::<FifoBarrierCachedState>()
                && states
                    .cached_state
                    .get::<FifoBarrierCachedState>()
                    .current()
                    .barrier
                    .is_some();
        });
        fifo
    }

    pub(crate) fn fullscreen_tearing_transition(&self, output: &str) -> bool {
        self.shell.presentation_transaction_is_active()
            || self.presentation_swap_is_incomplete()
            || self.shell.fullscreen_appearance_animating(output)
    }

    pub(crate) fn primary_scanout_candidate_outputs(&self) -> Vec<String> {
        if self.is_session_locked()
            || self.overview_presented()
            || self.dnd_icon_surface().is_some()
        {
            return Vec::new();
        }
        self.shell
            .fullscreen_output_names()
            .into_iter()
            .filter(|output| Some(*output) != self.shell.presented_special_output_name())
            .filter(|output| !self.shell.window_move_blocks_scanout(output))
            .filter(|output| !self.shell.window_resize_paces_output(output))
            .filter(|output| !self.shell.window_open_paces_output(output))
            .filter(|output| !self.shell.window_close_paces_output(output))
            .filter(|output| !self.shell.workspace_transition_owns_output(output))
            .filter(|output| !self.overlay_fade_paces_output(output))
            .map(str::to_owned)
            .collect()
    }

    pub(crate) fn on_demand_adaptive_sync_outputs(&self) -> Vec<String> {
        if self.is_session_locked()
            || self.overview_presented()
            || self.dnd_icon_surface().is_some()
        {
            return Vec::new();
        }
        let special = self.shell.presented_special_output_name();
        self.shell
            .on_demand_adaptive_sync_outputs()
            .into_iter()
            .filter(|output| Some(output.as_str()) != special)
            .collect()
    }

    /// the scene for one purpose
    pub(crate) fn scene_elements(&mut self, purpose: ScenePurpose) -> Vec<SceneElement> {
        if self.is_session_locked() {
            self.settle_visual_presentation();
            return self.session_lock_scene_elements();
        }
        let fullscreen_outputs = self
            .shell
            .presented_fullscreen_output_names()
            .into_iter()
            .filter(|_| !self.overview_presented())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let on_fullscreen_output = |element: &SceneElement| {
            fullscreen_outputs
                .iter()
                .any(|output| output == element.output_name())
        };
        let (special, shell): (Vec<_>, Vec<_>) = self
            .shell
            .scene_elements(purpose)
            .into_iter()
            .partition(SceneElement::is_special);
        let mut elements = self.overlay_scene_elements();
        if let Some(index) = elements.iter().position(|element| {
            matches!(element, SceneElement::Memory(memory) if memory.overlay == crate::shell::SceneOverlay::Switcher)
        }) && let Some(preview) = self.switcher_preview_element(purpose)
        {
            elements.insert(index, preview);
        }
        elements.extend(self.input_method_scene_elements(purpose));
        elements.extend(self.layer_scene_elements(&[Layer::Overlay], purpose));
        elements.extend(special);
        elements.extend(self.shell.special_dim_element());
        elements.extend(self.shell.special_blur_element());
        elements.extend(
            shell
                .iter()
                .filter(|element| on_fullscreen_output(element))
                .cloned(),
        );
        elements.extend(
            self.layer_scene_elements(&[Layer::Top], purpose)
                .into_iter()
                .filter(|element| !on_fullscreen_output(element)),
        );
        let popups = self
            .layer_scene_elements_part(
                &[Layer::Bottom, Layer::Background],
                purpose,
                LayerScenePart::Popups,
            )
            .into_iter()
            .filter(|element| !on_fullscreen_output(element))
            .collect::<Vec<_>>();
        let (foreground, backdrop) = if self.overview_presented() {
            (Vec::new(), popups)
        } else {
            (popups, Vec::new())
        };
        elements.extend(foreground);
        elements.extend(
            shell
                .into_iter()
                .filter(|element| !on_fullscreen_output(element)),
        );
        elements.extend(backdrop);
        elements.extend(
            self.layer_scene_elements_part(
                &[Layer::Bottom, Layer::Background],
                purpose,
                LayerScenePart::Roots,
            )
            .into_iter()
            .filter(|element| !on_fullscreen_output(element)),
        );
        self.shell.resolve_dim_around(&mut elements);
        elements
    }

    pub(crate) fn scene_surfaces(&self) -> Vec<SceneSurface> {
        if self.is_session_locked() {
            return self.session_lock_scene_surfaces();
        }
        let fullscreen_outputs = if self.overview_presented() {
            Vec::new()
        } else {
            self.shell.presented_fullscreen_output_names()
        };
        let on_fullscreen_output =
            |surface: &SceneSurface| fullscreen_outputs.contains(&surface.output_name.as_str());
        let (special, shell): (Vec<_>, Vec<_>) = self
            .shell
            .scene_surfaces()
            .into_iter()
            .partition(|surface| surface.special);
        let mut surfaces = self
            .input_method_scene_surface()
            .into_iter()
            .collect::<Vec<_>>();
        surfaces.extend(self.layer_scene_surfaces(&[Layer::Overlay]));
        surfaces.extend(special);
        surfaces.extend(
            shell
                .iter()
                .filter(|surface| on_fullscreen_output(surface))
                .cloned(),
        );
        surfaces.extend(
            self.layer_scene_surfaces(&[Layer::Top])
                .into_iter()
                .filter(|surface| !on_fullscreen_output(surface)),
        );
        let popups = self
            .layer_scene_surfaces_part(&[Layer::Bottom, Layer::Background], LayerScenePart::Popups)
            .into_iter()
            .filter(|surface| !on_fullscreen_output(surface))
            .collect::<Vec<_>>();
        let (foreground, backdrop) = if self.overview_presented() {
            (Vec::new(), popups)
        } else {
            (popups, Vec::new())
        };
        surfaces.extend(foreground);
        surfaces.extend(
            shell
                .into_iter()
                .filter(|surface| !on_fullscreen_output(surface)),
        );
        surfaces.extend(backdrop);
        surfaces.extend(
            self.layer_scene_surfaces_part(
                &[Layer::Bottom, Layer::Background],
                LayerScenePart::Roots,
            )
            .into_iter()
            .filter(|surface| !on_fullscreen_output(surface)),
        );
        surfaces
    }

    fn layer_scene_surfaces(&self, layers: &[Layer]) -> Vec<SceneSurface> {
        self.layer_scene_surfaces_part(layers, LayerScenePart::All)
    }

    fn layer_scene_surfaces_part(
        &self,
        layers: &[Layer],
        part: LayerScenePart,
    ) -> Vec<SceneSurface> {
        let blur = self.shell.global_protocol_blur();
        self.layers.scene_surfaces(layers, blur, part)
    }

    fn layer_scene_elements(
        &mut self,
        layers: &[Layer],
        purpose: ScenePurpose,
    ) -> Vec<SceneElement> {
        self.layer_scene_elements_part(layers, purpose, LayerScenePart::All)
    }

    fn layer_scene_elements_part(
        &mut self,
        layers: &[Layer],
        purpose: ScenePurpose,
        part: LayerScenePart,
    ) -> Vec<SceneElement> {
        let blur = self.shell.global_protocol_blur();
        let shadow = self.shell.global_shadow();
        let mut elements = self
            .layers
            .scene_elements(layers, blur, shadow, purpose, part);
        if !self.overview_presented() {
            return elements;
        }
        let fullscreen = self.shell.presented_fullscreen_output_names();
        let hidden_layers = layers
            .iter()
            .any(|layer| matches!(layer, Layer::Top | Layer::Bottom | Layer::Background));
        for element in &mut elements {
            let alpha = self
                .shell
                .overview_progress(element.output_name(), !purpose.may_block());
            if !hidden_layers || !fullscreen.contains(&element.output_name()) {
                continue;
            }
            match element {
                SceneElement::Surface(surface) => {
                    surface.snapshot_opacity = Some(surface.opacity);
                    surface.opacity *= alpha;
                    if let Some(blur) = &mut surface.protocol_blur {
                        blur.snapshot_alpha = Some(blur.alpha);
                        blur.alpha *= alpha;
                    }
                }
                SceneElement::Blur(effect) => {
                    effect.snapshot_alpha = Some(effect.alpha);
                    effect.alpha *= alpha;
                }
                SceneElement::Border(border) => border.fill = border.fill.scaled(alpha),
                SceneElement::DimAround(dim) => dim.fade(alpha),
                SceneElement::CloseFade(close) => {
                    close.alpha *= alpha;
                    for effect in &mut close.effects {
                        effect.alpha *= alpha;
                    }
                    if let Some(shadow) = &mut close.shadow {
                        shadow.fill = shadow.fill.scaled(alpha);
                    }
                }
                _ => {}
            }
        }
        let mut joined = Vec::new();
        for mut element in elements {
            let alpha = self
                .shell
                .overview_progress(element.output_name(), !purpose.may_block());
            if let SceneElement::DimAround(dim) = &mut element {
                let hidden = hidden_layers && fullscreen.contains(&dim.output_name());
                if !hidden {
                    let mut ordinary = dim.clone();
                    ordinary.fade(1.0 - alpha);
                    if ordinary.is_visible() {
                        joined.push(SceneElement::DimAround(ordinary));
                    }
                    dim.fade(alpha);
                }
                dim.for_overview();
                if !dim.is_visible() {
                    continue;
                }
            }
            joined.push(element);
        }
        joined
    }

    pub(in crate::protocol) fn repair_keyboard_focus(&mut self) {
        let change = self.shell.repair_keyboard_focus();
        self.apply_keyboard_focus(change);
    }

    pub(in crate::protocol) fn apply_keyboard_focus(
        &mut self,
        change: Option<KeyboardFocusChange>,
    ) {
        self.update_keyboard_focus();
        if change.is_some() {
            self.sync_workspace_protocol();
        }
        self.redraw_requested |= change.is_some();
    }

    pub(in crate::protocol) fn surface_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<PointerTarget> {
        if self.is_session_locked() {
            return self.session_lock_surface_under(point);
        }
        self.overlay_pointer_target(point).or_else(|| {
            if self.overview_owns_input() {
                return (self.overview_presented() || !self.shell.presented_fullscreen_at(point))
                    .then(|| {
                        self.layers
                            .surface_under(point, &[Layer::Top], LayerScenePart::All)
                    })
                    .flatten();
            }
            if self.shell.special_workspace_presented_at(point) {
                return self.shell.special_surface_under(point);
            }
            if self.shell.presented_fullscreen_at(point) {
                self.shell.surface_under(point)
            } else {
                self.layer_above_windows_under(point)
                    .or_else(|| self.shell.surface_under(point))
                    .or_else(|| {
                        self.layers.surface_under(
                            point,
                            &[Layer::Bottom, Layer::Background],
                            LayerScenePart::Roots,
                        )
                    })
            }
        })
    }

    pub(super) fn overlay_pointer_target(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<PointerTarget> {
        self.input_method_surface_under(point).or_else(|| {
            self.layers
                .surface_under(point, &[Layer::Overlay], LayerScenePart::All)
        })
    }

    pub(super) fn layer_above_windows_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<PointerTarget> {
        self.layers
            .surface_under(point, &[Layer::Top], LayerScenePart::All)
            .or_else(|| {
                self.layers.surface_under(
                    point,
                    &[Layer::Bottom, Layer::Background],
                    LayerScenePart::Popups,
                )
            })
    }

    pub(in crate::protocol) fn pointer_binding_context(
        &self,
        target: Option<&PointerTarget>,
        on_output: bool,
    ) -> sweets_config::BindingContext {
        let point = self.input.pointer_location;
        if on_output
            && target.is_none()
            && !self.is_session_locked()
            && !self.pointer.is_grabbed()
            && !self.overview_owns_input()
            && !self.shell.special_workspace_presented_at(point)
            && !self.shell.presented_fullscreen_at(point)
            && !self.config_error_bars.contains_point(point)
            && !self.bindings_overlay.contains_point(point)
            && !self.mode_indicator.contains_point(point)
            && !self.quit.contains_point(point)
            && !self.switcher_overlay.contains_point(point)
            && self.outputs.iter().any(|output| {
                output.size.w > 0
                    && output.size.h > 0
                    && Rectangle::new(output.output.current_location(), output.size)
                        .to_f64()
                        .contains(point)
                    && self.output_is_powered(&output.output.name())
            })
        {
            sweets_config::BindingContext::Desktop
        } else {
            sweets_config::BindingContext::All
        }
    }

    /// whether the composited scene contains `surface` anywhere in a tree
    pub(in crate::protocol) fn surface_is_visible(&self, surface: &WlSurface) -> bool {
        self.surface_visibility(|surface| self.shell.scene_contains_surface(surface))(surface)
    }

    /// the window `surface` draws in, when a commit that leaves it in place changes nothing else.
    /// Empty when the commit has to redraw every output
    pub(in crate::protocol) fn settled_window_surfaces(
        &self,
        surface: &WlSurface,
    ) -> Vec<SceneSurface> {
        if self.is_session_locked()
            || self.overview_presented()
            || self.shell.presentation_transaction_is_active()
            || self.switcher_preview_contains_surface(surface)
        {
            return Vec::new();
        }
        self.shell.shown_window_surfaces(surface)
    }

    /// asks for a redraw of the outputs that show `window`, and returns whether there is one
    pub(in crate::protocol) fn request_window_redraw(&mut self, window: &[SceneSurface]) -> bool {
        let mut shown = false;
        for output in &mut self.outputs {
            let name = output.output.name();
            let geometry = Rectangle::new(output.output.current_location(), output.size);
            if window
                .iter()
                .any(|surface| surface.visible_on_output(&name, geometry))
            {
                output.needs_redraw = true;
                shown = true;
            }
        }
        shown
    }

    pub(in crate::protocol) fn retain_visible_surfaces(&self, surfaces: &mut Vec<WlSurface>) {
        // one shell scene answers for the whole batch
        let scene = OnceCell::new();
        surfaces.retain(self.surface_visibility(|surface| {
            scene
                .get_or_init(|| self.shell.scene_surfaces())
                .iter()
                .any(|visible| {
                    visible.has_visible_area() && surface_tree_contains(&visible.surface, surface)
                })
        }));
    }

    /// asks the lock screen, or input methods and layers before the costlier `shell_contains`
    fn surface_visibility<'a>(
        &'a self,
        shell_contains: impl Fn(&WlSurface) -> bool + 'a,
    ) -> impl Fn(&WlSurface) -> bool + 'a {
        let locked = self.is_session_locked();
        let scene = OnceCell::new();
        let fullscreen = OnceCell::new();
        move |surface| {
            if locked {
                return scene
                    .get_or_init(|| self.session_lock_scene_surfaces())
                    .iter()
                    .any(|visible| surface_tree_contains(&visible.surface, surface));
            }
            self.input_method_surface_is_visible(surface)
                || self.layers.scene_contains_surface(
                    surface,
                    fullscreen.get_or_init(|| self.shell.presented_fullscreen_output_names()),
                )
                || shell_contains(surface)
        }
    }

    pub(in crate::protocol) fn surface_output_assignments(&self) -> Vec<SurfaceOutputAssignment> {
        let mut assignments = self.shell.surface_output_assignments();
        let layers = self.layers.surface_output_assignments();
        assignments.retain(|assignment| {
            !layers
                .iter()
                .any(|layer| layer.surface == assignment.surface)
        });
        assignments.extend(layers);
        assignments.extend(
            self.input_method_surface_assignment()
                .into_iter()
                .map(single_output_assignment),
        );
        assignments.extend(
            self.session_lock_surface_assignments()
                .into_iter()
                .map(single_output_assignment),
        );
        assignments
    }

    pub(in crate::protocol) fn update_keyboard_focus(&mut self) {
        if self.is_session_locked() {
            let focus = self
                .session_lock_focus_surface()
                .map(KeyboardFocusTarget::wayland);
            let keyboard = self.keyboard.clone();
            if keyboard.current_focus() != focus {
                debug!(
                    surface = ?focus.as_ref().and_then(KeyboardFocusTarget::surface_id),
                    target = "session-lock",
                    "updated keyboard focus"
                );
                self.set_keyboard_focus_with_layout(focus);
                self.redraw_requested = true;
            }
            self.clear_text_input_focus();
            return;
        }
        let selected_output = self.shell.selected_output_name();
        let fullscreen = !self.overview_presented()
            && (self.shell.special_workspace_active()
                || selected_output.is_some_and(|selected| {
                    self.shell.fullscreen_output_names().contains(&selected)
                }));
        let focus = self
            .layers
            .keyboard_focus(selected_output, fullscreen)
            .map(KeyboardFocusTarget::wayland)
            .or_else(|| {
                (!self.overview_owns_input())
                    .then(|| self.shell.keyboard_focus_target())
                    .flatten()
            });
        let keyboard = self.keyboard.clone();
        if keyboard.current_focus() == focus {
            return;
        }
        let target = focus.as_ref().and_then(|focus| {
            let surface = focus.wl_surface_owned()?;
            Some(if self.layers.is_layer_root(&surface) {
                "layer"
            } else {
                self.shell
                    .toplevel_kind_label(&surface)
                    .unwrap_or("surface")
            })
        });
        debug!(
            surface = ?focus.as_ref().and_then(KeyboardFocusTarget::surface_id),
            ?target,
            "updated keyboard focus"
        );
        self.set_keyboard_focus_with_layout(focus);
        self.redraw_requested = true;
        self.sync_foreign_toplevel_protocol();
    }

    fn set_keyboard_focus_with_layout(&mut self, focus: Option<KeyboardFocusTarget>) {
        self.window_cycle = None;
        self.input.pending_pointer_focus = None;
        let keyboard = self.keyboard.clone();
        let previous = keyboard.current_focus();
        self.restore_physical_keyboard_after_virtual("keyboard-focus-change");

        if self.keyboard_track_layout == sweets_config::KeyboardTrackLayout::Window {
            let (current, count) = self.current_keyboard_layout();
            if let Some(id) = previous
                .as_ref()
                .and_then(KeyboardFocusTarget::wl_surface_owned)
                .and_then(|surface| self.shell.keyboard_focus_view(&surface))
            {
                self.shell.remember_keyboard_layout(id, current);
            }
            let wanted = focus
                .as_ref()
                .and_then(KeyboardFocusTarget::wl_surface_owned)
                .and_then(|surface| self.shell.keyboard_focus_view(&surface))
                .and_then(|id| self.shell.keyboard_layout(id))
                .map(|layout| layout.min(count.saturating_sub(1) as u32));
            if let Some(wanted) = wanted.filter(|wanted| *wanted != current) {
                // The leaving client must receive leave before the group changes,
                // and the entering client must receive its group with enter.
                keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
                self.restore_keyboard_layout(wanted);
            }
        }
        keyboard.set_focus(self, focus, SERIAL_COUNTER.next_serial());
        // Smithay calls SeatHandler under its keyboard guard. Dismiss only
        // after set_focus returns, and inspect the focus the grab actually accepted
        self.scratchpad_keyboard_focus_changed();
    }
}

fn single_output_assignment(
    (surface, preferred): (WlSurface, Option<String>),
) -> SurfaceOutputAssignment {
    SurfaceOutputAssignment::new(surface, preferred.clone().into_iter().collect(), preferred)
}
