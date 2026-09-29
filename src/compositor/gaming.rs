use tracing::info;

use super::State;

pub(super) struct GamingEffects {
    pub(super) blur: sweets_config::BlurConfig,
    pub(super) shadow: sweets_config::ShadowConfig,
    pub(super) animations: sweets_config::AnimationsConfig,
}

impl GamingEffects {
    pub(super) fn from_config(config: &sweets_config::Config, enabled: bool) -> Self {
        Self {
            blur: config
                .blur()
                .with_enabled(config.blur().enabled() && !enabled),
            shadow: config
                .shadow()
                .with_enabled(config.shadow().enabled() && !enabled),
            animations: config
                .animations()
                .with_enabled(config.animations().enabled() && !enabled),
        }
    }
}

impl State {
    /// Applies one session-wide visual override without changing the accepted Lua config.
    pub(crate) fn set_gaming_mode(&mut self, enabled: bool) -> bool {
        if self.gaming_mode == enabled {
            return false;
        }
        self.gaming_mode = enabled;
        self.set_gaming_mode_visuals(enabled);

        let effects = GamingEffects::from_config(self.active_config.current(), enabled);
        self.replace_blur_config(effects.blur);
        self.replace_shadow_config(effects.shadow);
        self.replace_animations_config(effects.animations);
        // opacity is a scene change even when no blur or shadow was configured
        self.capture_engine.invalidate();
        self.request_redraw();
        info!(enabled, "gaming mode changed");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::GamingEffects;
    use sweets_config::load_source;

    #[test]
    fn accepted_config_is_the_restore_source_even_after_a_reload() {
        let first = load_source(
            "first.lua",
            b"sweets.blur({ enabled = true, strength = 4 })\n\
              sweets.shadow({ enabled = true, range = 12 })\n\
              sweets.animations({ enabled = true })",
        )
        .expect("first config should load");
        let second = load_source(
            "second.lua",
            b"sweets.blur({ enabled = true, strength = 9 })\n\
              sweets.shadow({ enabled = true, range = 25 })\n\
              sweets.animations({ enabled = true })",
        )
        .expect("second config should load");

        let active = GamingEffects::from_config(&second, true);
        assert!(!active.blur.enabled());
        assert!(!active.shadow.enabled());
        assert!(!active.animations.enabled());
        assert_eq!(active.blur.strength(), second.blur().strength());
        assert_eq!(active.shadow.range(), second.shadow().range());
        assert_ne!(active.blur.strength(), first.blur().strength());

        let restored = GamingEffects::from_config(&second, false);
        assert_eq!(restored.blur, second.blur());
        assert_eq!(restored.shadow, second.shadow());
        assert_eq!(restored.animations, second.animations());
    }
}
