use smithay::input::keyboard::{Error as KeyboardError, XkbConfig};

use super::State;

impl State {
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
            let xkb_config = XkbConfig {
                rules: config.rules(),
                model: config.model(),
                layout: config.layout(),
                variant: config.variant(),
                options: (!config.options().is_empty()).then(|| config.options().to_owned()),
            };
            keyboard.set_xkb_config(self, xkb_config)?;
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

    pub(crate) fn replace_opening_rules(
        &mut self,
        generation: u64,
        rules: &[sweets_config::WindowRule],
    ) {
        self.shell.replace_opening_rules(generation, rules);
    }

    pub(crate) fn update_layout_config(
        &mut self,
        layout: Option<sweets_config::LayoutKind>,
        master_percent: Option<u8>,
        gaps: Option<&sweets_config::GapsConfig>,
        border: Option<&sweets_config::BorderConfig>,
    ) -> bool {
        let changed = self
            .shell
            .update_layout_config(layout, master_percent, gaps, border);
        self.redraw_requested |= changed;
        changed
    }

    pub(crate) fn request_redraw(&mut self) {
        self.redraw_requested = true;
    }
}
