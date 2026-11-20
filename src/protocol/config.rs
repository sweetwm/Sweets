use smithay::backend::input::InputTime;

use smithay::input::keyboard::{Error as KeyboardError, XkbConfig};

use super::{State, pointer_extensions::PointerSuspension};

impl State {
    pub(crate) fn replace_icon_theme(&mut self, theme: Option<&str>) {
        self.shell.replace_icon_theme(theme);
        self.redraw_requested = true;
    }

    pub(crate) fn set_gaming_mode_visuals(&mut self, enabled: bool) {
        self.shell.set_gaming_mode(enabled);
    }

    pub(crate) fn replace_exit_cover_on_open(&mut self, policy: sweets_config::ExitCoverOnOpen) {
        self.shell.replace_exit_cover_on_open(policy);
    }

    pub(crate) fn replace_keyboard_track_layout(
        &mut self,
        tracking: sweets_config::KeyboardTrackLayout,
    ) {
        if tracking != self.keyboard_track_layout {
            self.shell.reset_keyboard_layouts();
            self.keyboard_track_layout = tracking;
        }
    }

    pub(crate) fn replace_window_config(&mut self, config: sweets_config::WindowConfig) {
        self.shell.replace_window_config(config);
        self.redraw_requested = true;
    }

    pub(crate) fn replace_blur_config(&mut self, config: sweets_config::BlurConfig) -> bool {
        let visible_protocol_request = self
            .scene_surfaces()
            .iter()
            .any(|surface| super::surface_tree_has_blur(&surface.surface));
        let visible_layer_forced_blur =
            !self.is_session_locked() && self.layers.has_visible_forced_blur();
        self.shell.replace_blur_config(config)
            || visible_protocol_request
            || visible_layer_forced_blur
    }

    pub(crate) fn replace_shadow_config(&mut self, config: sweets_config::ShadowConfig) -> bool {
        self.shell.replace_shadow_config(config)
    }

    pub(crate) fn replace_new_window(&mut self, placement: sweets_config::NewWindowPlacement) {
        self.shell.replace_new_window(placement);
    }

    pub(crate) fn replace_reorder_ratio(&mut self, ratio: sweets_config::ReorderRatio) {
        self.shell.replace_reorder_ratio(ratio);
    }

    pub(crate) fn replace_floating_placement(
        &mut self,
        placement: sweets_config::FloatingPlacement,
    ) {
        self.shell.replace_floating_placement(placement);
    }

    pub(crate) fn replace_floating_step(&mut self, step: u16) {
        self.shell.replace_floating_step(step);
    }

    pub(crate) fn replace_gaps_step(&mut self, step: u16) {
        self.shell.replace_gaps_step(step);
    }

    pub(crate) fn replace_layout_cycle(&mut self, cycle: &[sweets_config::LayoutKind]) {
        self.shell.replace_layout_cycle(cycle);
    }

    pub(crate) fn replace_snap(&mut self, snap: sweets_config::SnapConfig) {
        self.shell.replace_snap(snap);
    }

    pub(crate) fn replace_border_resize(&mut self, policy: sweets_config::BorderResize) {
        self.shell.replace_border_resize(policy);
        // a reload that switches the policy off owes the cursor back
        self.sync_border_resize_cursor();
    }

    pub(crate) fn replace_insert_hint(&mut self, paint: Option<sweets_config::BorderPaint>) {
        self.shell.replace_insert_hint(paint);
    }

    pub(crate) fn replace_spawn_origin(&mut self, policy: sweets_config::SpawnOrigin) {
        // tokens already minted keep the lifetime they were issued with
        self.spawn_origin = policy;
    }

    /// installs the per-output style overrides resolved from monitor rules
    pub(crate) fn replace_output_overrides(&mut self, rules: &[sweets_config::MonitorRule]) {
        let overrides = crate::desktop::OutputOverrides::from_resolved_rules(rules);
        self.redraw_requested |= self.shell.replace_output_overrides(overrides);
    }

    pub(crate) fn replace_startup_focus_output(&mut self, output: Option<String>) {
        self.shell.replace_startup_focus_output(output);
    }

    pub(crate) fn apply_keyboard_config(
        &mut self,
        config: &sweets_config::KeyboardConfig,
        keymap_changed: bool,
        repeat_changed: bool,
        numlock_changed: bool,
    ) -> Result<(), KeyboardError> {
        let keyboard = self.keyboard.clone();
        let previous_modifiers = keyboard.modifier_state();
        if keymap_changed {
            self.input.cancel_tap_candidate();
            self.input.cancel_binding_hold();
            self.input
                .cancel_binding_repeat(crate::input::BindingRepeatCancel::KeymapChanged);
            let physical_keymap = self.virtual_keyboard.prepare_physical_keymap(config)?;
            self.restore_physical_keyboard_after_virtual("physical-keymap-replaced");
            let xkb_config = XkbConfig {
                rules: config.rules(),
                model: config.model(),
                layout: config.layout(),
                variant: config.variant(),
                options: (!config.options().is_empty()).then(|| config.options().to_owned()),
            };
            keyboard.set_xkb_config(self, xkb_config)?;
            self.virtual_keyboard
                .commit_physical_keymap(physical_keymap);
        }
        if keymap_changed || numlock_changed {
            let mut modifiers = previous_modifiers;
            modifiers.num_lock = config.numlock();
            if keyboard.set_modifier_state(modifiers) != 0 {
                keyboard.advertise_modifier_state(self);
            }
            self.pending_keyboard_leds = Some(keyboard.led_state());
        }
        if repeat_changed {
            keyboard.change_repeat_info(config.repeat_rate(), config.repeat_delay());
            self.input.replace_key_repeat(config);
        }
        Ok(())
    }

    pub(crate) fn keyboard_led_state(&self) -> smithay::input::keyboard::LedState {
        self.keyboard.led_state()
    }

    pub(crate) fn take_pending_keyboard_leds(
        &mut self,
    ) -> Option<smithay::input::keyboard::LedState> {
        self.pending_keyboard_leds.take()
    }

    pub(crate) fn replace_bindings(&mut self, config: &sweets_config::Config) {
        self.input.replace_bindings(config);
    }

    pub(crate) fn replace_gestures(&mut self, config: &sweets_config::GestureConfig) {
        self.input.replace_gestures(config);
    }

    pub(crate) fn cancel_pending_shortcut_sequence(&mut self) {
        self.input.cancel_pending_shortcut_sequence();
    }

    pub(crate) fn replace_pointer_config(&mut self, config: sweets_config::PointerConfig) {
        let cursor_visibility_changed = self.input.replace_pointer_config(config);
        self.finish_cursor_visibility_change(cursor_visibility_changed);
    }

    pub(crate) fn replace_special_config(&mut self, config: sweets_config::SpecialConfig) {
        self.shell.replace_special_config(config);
        self.redraw_requested = true;
    }

    /// applies the special workspace names an accepted configuration addresses
    pub(crate) fn replace_special_names(&mut self, names: &[sweets_config::SpecialName]) {
        self.shell.replace_special_names(names);
    }

    pub(crate) fn replace_opening_rules(
        &mut self,
        generation: u64,
        rules: &[sweets_config::WindowRule],
    ) {
        self.shell.replace_opening_rules(generation, rules);
    }

    pub(crate) fn replace_appearance_rules(
        &mut self,
        generation: u64,
        rules: &[sweets_config::WindowRule],
    ) -> crate::shell::appearance::AppearanceUpdate {
        self.shell.replace_appearance_rules(generation, rules)
    }

    pub(crate) fn replace_layer_rules(
        &mut self,
        rules: &[sweets_config::LayerRule],
    ) -> crate::shell::LayerAppearanceUpdate {
        self.layers.replace_rules(rules)
    }

    pub(crate) fn replace_workspace_count(&mut self, count: u8) -> bool {
        if !self.shell.replace_workspace_count(count) {
            return false;
        }
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested = true;
        true
    }

    pub(crate) fn replace_workspace_mode(&mut self, mode: sweets_config::WorkspaceMode) -> bool {
        if !self.shell.replace_workspace_mode(mode) {
            return false;
        }
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested = true;
        true
    }

    pub(crate) fn update_layout_config(
        &mut self,
        update: crate::shell::LayoutConfigUpdate<'_>,
    ) -> bool {
        let changed = self.shell.update_layout_config(update);
        self.redraw_requested |= changed;
        changed
    }

    pub(crate) fn request_redraw(&mut self) {
        self.redraw_requested = true;
    }
}
