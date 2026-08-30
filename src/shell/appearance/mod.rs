pub(super) mod border;
pub(super) mod effect;
pub(super) mod visual;
pub(super) mod window;

use std::sync::Arc;

use sweets_config::{ViewAppearance, ViewIdentity, WindowRule, resolve_view_appearance};
use tracing::debug;

use super::{ShellState, View};
use crate::{desktop::ViewId, layout::LayoutRect};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct AppearanceRuleSet {
    generation: u64,
    rules: Arc<[WindowRule]>,
}

impl AppearanceRuleSet {
    pub(super) fn new(generation: u64, rules: &[WindowRule]) -> Self {
        Self {
            generation,
            rules: rules.into(),
        }
    }

    pub(super) fn resolve(&self, identity: &ViewIdentity) -> AppearanceDecision {
        AppearanceDecision {
            generation: self.generation,
            appearance: resolve_view_appearance(&self.rules, identity),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct AppearanceDecision {
    generation: u64,
    appearance: ViewAppearance,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PresentedAppearance {
    decision: AppearanceDecision,
    blur: sweets_config::BlurConfig,
    blur_epoch: u64,
    corner_radius: sweets_config::CornerRadius,
}

impl PresentedAppearance {
    pub(super) fn new(
        decision: AppearanceDecision,
        blur: sweets_config::BlurConfig,
        blur_epoch: u64,
        corner_radius: sweets_config::CornerRadius,
    ) -> Self {
        Self {
            decision,
            blur,
            blur_epoch,
            corner_radius,
        }
    }

    pub(super) fn replace_decision(&mut self, decision: AppearanceDecision) {
        self.decision = decision;
    }

    pub(super) fn replace_blur(&mut self, blur: sweets_config::BlurConfig, blur_epoch: u64) {
        self.blur = blur;
        self.blur_epoch = blur_epoch;
    }

    pub(super) fn opacity(self) -> f32 {
        self.decision.opacity()
    }

    pub(super) fn popup_opacity(self) -> f32 {
        self.popup_opacity_value().value()
    }

    pub(super) fn popup_opacity_value(self) -> sweets_config::ViewOpacity {
        self.decision.popup_opacity_value()
    }

    pub(super) fn popup_blur(self) -> Option<bool> {
        self.decision.popup_blur()
    }

    pub(super) fn popup_protocol_blur_enabled(self) -> bool {
        self.blur.enabled()
            && match self.popup_blur() {
                Some(enabled) => enabled,
                None => !self.blur_vetoed(),
            }
    }

    pub(super) fn forced_popup_blur(self) -> bool {
        self.blur.enabled() && self.popup_blur() == Some(true)
    }

    pub(super) fn popup_blur_mode(self) -> sweets_config::BlurMode {
        self.decision
            .popup_blur_mode()
            .or_else(|| self.decision.blur_mode())
            .unwrap_or(self.blur.mode())
    }

    pub(super) fn popup_corner_radius(self) -> sweets_config::CornerRadius {
        self.decision.popup_corner_radius().unwrap_or_default()
    }

    pub(super) fn blur_enabled(self) -> bool {
        self.blur.enabled()
    }

    pub(super) fn blur_vetoed(self) -> bool {
        self.decision.blur() == Some(false)
    }

    pub(super) fn forced_blur(self) -> bool {
        self.blur.enabled() && self.decision.blur() == Some(true)
    }

    pub(super) fn blur_mode(self) -> sweets_config::BlurMode {
        self.decision.blur_mode().unwrap_or(self.blur.mode())
    }

    pub(super) fn blur_strength(self) -> sweets_config::BlurStrength {
        self.blur.strength()
    }

    pub(super) fn blur_noise(self) -> sweets_config::BlurNoise {
        self.blur.noise()
    }

    pub(super) fn visual_epoch(self) -> u64 {
        self.blur_epoch
            .wrapping_add(self.decision.generation().rotate_left(32))
    }

    pub(super) fn corner_radius(self) -> sweets_config::CornerRadius {
        self.corner_radius
    }
}

impl AppearanceDecision {
    pub(super) fn generation(self) -> u64 {
        self.generation
    }

    pub(super) fn opacity(self) -> f32 {
        self.appearance.opacity().value()
    }

    pub(super) fn blur(self) -> Option<bool> {
        self.appearance.blur()
    }

    pub(super) fn blur_mode(self) -> Option<sweets_config::BlurMode> {
        self.appearance.blur_mode()
    }

    pub(super) fn popup_opacity(self) -> f32 {
        self.popup_opacity_value().value()
    }

    pub(super) fn popup_opacity_value(self) -> sweets_config::ViewOpacity {
        self.appearance.popups().opacity()
    }

    pub(super) fn popup_blur(self) -> Option<bool> {
        self.appearance.popups().blur()
    }

    pub(super) fn popup_blur_mode(self) -> Option<sweets_config::BlurMode> {
        self.appearance.popups().blur_mode()
    }

    pub(super) fn popup_corner_radius(self) -> Option<sweets_config::CornerRadius> {
        self.appearance.popups().corner_radius()
    }

    fn same_effective_appearance(self, other: Self) -> bool {
        self.appearance == other.appearance
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct AppearanceUpdate {
    pub(crate) effective_changed: bool,
    pub(crate) visible_changed: bool,
}

impl ShellState {
    pub(super) fn current_presented_appearance(
        &self,
        view_id: ViewId,
        outer: LayoutRect,
    ) -> Option<PresentedAppearance> {
        let view = self.views.iter().find(|view| view.id() == view_id)?;
        Some(PresentedAppearance::new(
            view.appearance_decision(),
            self.blur,
            self.blur_epoch,
            self.effective_corner_radius(view_id, outer),
        ))
    }

    pub(super) fn presented_appearance(&self, view: &View) -> PresentedAppearance {
        self.presented_appearance_for(view.id()).unwrap_or_else(|| {
            let radius = self
                .desktop
                .target(view.id())
                .map(|outer| self.effective_corner_radius(view.id(), outer))
                .unwrap_or_default();
            PresentedAppearance::new(
                view.appearance_decision(),
                self.blur,
                self.blur_epoch,
                radius,
            )
        })
    }

    pub(crate) fn global_protocol_blur(&self) -> Option<super::SceneProtocolBlur> {
        self.blur.enabled().then_some(super::SceneProtocolBlur {
            mode: self.blur.mode(),
            strength: self.blur.strength(),
            noise: self.blur.noise(),
            alpha: 1.0,
            radius: Default::default(),
            visual_epoch: self.blur_epoch,
        })
    }

    pub(crate) fn replace_blur_config(&mut self, config: sweets_config::BlurConfig) -> bool {
        if self.blur == config {
            return false;
        }
        let old = self.blur;
        let visible_changed = self.views.iter().any(|view| {
            self.presented_target(view.id()).is_some()
                && (effective_blur(old, view.appearance_decision())
                    != effective_blur(config, view.appearance_decision())
                    || effective_popup_blur(old, view.appearance_decision())
                        != effective_popup_blur(config, view.appearance_decision()))
        });
        self.blur = config;
        self.blur_epoch = self.blur_epoch.wrapping_add(1);
        let ids = self.views.iter().map(View::id).collect::<Vec<_>>();
        let epoch = self.blur_epoch;
        for id in ids {
            self.replace_presented_appearance_blur(id, config, epoch);
        }
        visible_changed
    }

    pub(crate) fn replace_appearance_rules(
        &mut self,
        generation: u64,
        rules: &[WindowRule],
    ) -> AppearanceUpdate {
        let next = AppearanceRuleSet::new(generation, rules);
        let resolved = self
            .views
            .iter()
            .enumerate()
            .filter_map(|(index, view)| {
                let identity = view.opening_decision()?.identity();
                Some((index, next.resolve(identity)))
            })
            .collect::<Vec<_>>();

        let mut update = AppearanceUpdate::default();
        let mut updated = Vec::new();
        for (index, decision) in &resolved {
            if self.views[*index]
                .appearance_decision()
                .same_effective_appearance(*decision)
            {
                continue;
            }
            update.effective_changed = true;
            update.visible_changed |= self.presented_target(self.views[*index].id()).is_some();
        }

        self.appearance_rules = next;
        for (index, decision) in resolved {
            let view = &mut self.views[index];
            if !view
                .appearance_decision()
                .same_effective_appearance(decision)
            {
                debug!(
                    view = ?view.id(),
                    appearance_generation = decision.generation,
                    opacity = decision.opacity(),
                    popup_opacity = decision.popup_opacity(),
                    popup_blur = ?decision.popup_blur(),
                    popup_blur_mode = ?decision.popup_blur_mode(),
                    popup_corner_radius = ?decision.popup_corner_radius(),
                    "updated live view appearance"
                );
            }
            view.set_appearance_decision(decision);
            updated.push((view.id(), decision));
        }
        for (view_id, decision) in updated {
            self.replace_presented_appearance_decision(view_id, decision);
        }
        update
    }
}

fn effective_blur(
    global: sweets_config::BlurConfig,
    appearance: AppearanceDecision,
) -> Option<(
    sweets_config::BlurMode,
    sweets_config::BlurStrength,
    sweets_config::BlurNoise,
)> {
    if !global.enabled() || appearance.blur() != Some(true) {
        return None;
    }
    let mode = appearance.blur_mode().unwrap_or(global.mode());
    Some((mode, global.strength(), global.noise()))
}

fn effective_popup_blur(
    global: sweets_config::BlurConfig,
    appearance: AppearanceDecision,
) -> Option<(
    sweets_config::BlurMode,
    sweets_config::BlurStrength,
    sweets_config::BlurNoise,
)> {
    if !global.enabled() || appearance.popup_blur() != Some(true) {
        return None;
    }
    let mode = appearance
        .popup_blur_mode()
        .or_else(|| appearance.blur_mode())
        .unwrap_or(global.mode());
    Some((mode, global.strength(), global.noise()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sweets_config::{BlurMode, ViewIdentity, load_source};

    use super::{AppearanceRuleSet, PresentedAppearance};

    #[test]
    fn replacement_generation_does_not_change_an_equal_effective_value() {
        let first = load_source(
            Path::new("/test/first.lua"),
            br#"sweets.window_rule({ app_id = "foot", opacity = 0.75 })"#,
        )
        .expect("first appearance config should load");
        let second = load_source(
            Path::new("/test/second.lua"),
            br#"
                sweets.window_rule({ backend = "xdg", opacity = 0.5 })
                sweets.window_rule({ app_id = "foot", opacity = 0.75 })
            "#,
        )
        .expect("second appearance config should load");
        let identity = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);

        let first = AppearanceRuleSet::new(3, first.window_rules()).resolve(&identity);
        let second = AppearanceRuleSet::new(4, second.window_rules()).resolve(&identity);
        assert_eq!(first.opacity(), 0.75);
        assert_eq!(second.opacity(), 0.75);
        assert!(first.same_effective_appearance(second));
        assert_ne!(
            first, second,
            "the accepted generation remains observable internally"
        );
    }

    #[test]
    fn held_geometry_mask_survives_live_appearance_and_blur_replacement() {
        let initial = load_source(
            Path::new("/test/initial.lua"),
            br#"
                sweets.blur({ enabled = true, strength = 8 })
                sweets.window_rule({ app_id = "foot", opacity = 0.75, blur = true, popups = { opacity = 0.9 } })
            "#,
        )
        .expect("initial appearance config should load");
        let replacement = load_source(
            Path::new("/test/replacement.lua"),
            br#"
                sweets.blur({ enabled = true, strength = 14, noise = 0.2 })
                sweets.window_rule({ app_id = "foot", opacity = 0.5, blur = true, popups = { opacity = 0.6 } })
            "#,
        )
        .expect("replacement appearance config should load");
        let identity = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);
        let mut held = PresentedAppearance::new(
            AppearanceRuleSet::new(1, initial.window_rules()).resolve(&identity),
            initial.blur(),
            4,
            sweets_config::CornerRadius::uniform(12),
        );

        held.replace_decision(
            AppearanceRuleSet::new(2, replacement.window_rules()).resolve(&identity),
        );
        held.replace_blur(replacement.blur(), 5);

        assert_eq!(held.opacity(), 0.5);
        assert_eq!(held.popup_opacity(), 0.6);
        assert_eq!(held.blur_strength().value(), 14);
        assert_eq!(
            held.corner_radius(),
            sweets_config::CornerRadius::uniform(12)
        );
    }

    #[test]
    fn explicit_popup_blur_overrides_window_veto_and_has_its_own_mode() {
        let config = load_source(
            Path::new("/test/popup-blur.lua"),
            br#"
                sweets.blur({ enabled = true, mode = "scene" })
                sweets.window_rule({
                    app_id = "foot",
                    blur = false,
                    popups = {
                        blur = true,
                        blur_mode = "optimized",
                        corner_radius = {
                            top_left = 2,
                            top_right = 4,
                            bottom_right = 6,
                            bottom_left = 8,
                        },
                    },
                })
            "#,
        )
        .expect("popup blur config should load");
        let identity = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);
        let appearance = PresentedAppearance::new(
            AppearanceRuleSet::new(1, config.window_rules()).resolve(&identity),
            config.blur(),
            1,
            Default::default(),
        );

        assert!(appearance.blur_vetoed());
        assert!(appearance.popup_protocol_blur_enabled());
        assert!(appearance.forced_popup_blur());
        assert_eq!(appearance.popup_blur_mode(), BlurMode::Optimized);
        assert_eq!(appearance.popup_corner_radius().corners(), [2, 4, 6, 8]);
    }

    #[test]
    fn omitted_popup_blur_preserves_the_window_protocol_veto() {
        let config = load_source(
            Path::new("/test/popup-blur-inherit.lua"),
            br#"
                sweets.blur({ enabled = true })
                sweets.window_rule({ app_id = "foot", blur = false, popups = { opacity = 0.8 } })
            "#,
        )
        .expect("inherited popup blur config should load");
        let identity = ViewIdentity::xdg(Some("foot".to_owned()), None, false, false);
        let appearance = PresentedAppearance::new(
            AppearanceRuleSet::new(1, config.window_rules()).resolve(&identity),
            config.blur(),
            1,
            Default::default(),
        );

        assert!(!appearance.popup_protocol_blur_enabled());
        assert!(!appearance.forced_popup_blur());
    }
}
