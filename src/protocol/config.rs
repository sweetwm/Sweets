use smithay::input::keyboard::{Error as KeyboardError, XkbConfig};

use super::State;

impl State {
    pub(crate) fn apply_keyboard_config(
        &mut self,
        config: &sweets_config::KeyboardConfig,
        keymap_changed: bool,
        repeat_changed: bool,
    ) -> Result<(), KeyboardError> {
        let keyboard = self.keyboard.clone();
        if keymap_changed {
            let num_lock = keyboard.modifier_state().num_lock;
            let xkb_config = XkbConfig {
                rules: config.rules(),
                model: config.model(),
                layout: config.layout(),
                variant: config.variant(),
                options: (!config.options().is_empty()).then(|| config.options().to_owned()),
            };
            keyboard.set_xkb_config(self, xkb_config)?;

            let mut modifiers = keyboard.modifier_state();
            if modifiers.num_lock != num_lock {
                modifiers.num_lock = num_lock;
                keyboard.set_modifier_state(modifiers);
            }
        }
        if repeat_changed {
            keyboard.change_repeat_info(config.repeat_rate(), config.repeat_delay());
        }
        Ok(())
    }

    pub(crate) fn replace_bindings(&mut self, config: &sweets_config::Config) {
        self.input.replace_bindings(config);
    }

    pub(crate) fn update_layout_config(
        &mut self,
        master_percent: Option<u8>,
        gaps: Option<&sweets_config::GapsConfig>,
        border: Option<&sweets_config::BorderConfig>,
    ) -> bool {
        let changed = self
            .shell
            .update_layout_config(master_percent, gaps, border);
        self.redraw_requested |= changed;
        changed
    }

    pub(crate) fn request_redraw(&mut self) {
        self.redraw_requested = true;
    }
}
