pub(super) mod border;
pub(super) mod effect;
pub(super) mod opacity;
pub(crate) mod shadow;
pub(super) mod visual;
pub(super) mod window;

use std::sync::Arc;

use sweets_config::{
    DimState, OpacityState, ViewAppearance, ViewDim, ViewIdentity, ViewOpacity, WindowRule,
    resolve_view_appearance,
};
use tracing::debug;

use super::{ShellState, View};
use crate::{desktop::ViewId, layout::LayoutRect};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct AppearanceRuleSet {
    generation: u64,
    /// the global `sweets.window` appearance every rule overlays
    window: sweets_config::WindowConfig,
    rules: Arc<[WindowRule]>,
}

impl AppearanceRuleSet {
    pub(super) fn new(
        generation: u64,
        window: sweets_config::WindowConfig,
        rules: &[WindowRule],
    ) -> Self {
        Self {
            generation,
            window,
            rules: rules.into(),
        }
    }

    pub(super) fn resolve(&self, identity: &ViewIdentity) -> AppearanceDecision {
        AppearanceDecision {
            generation: self.generation,
            appearance: resolve_view_appearance(self.window, &self.rules, identity),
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
    shadow: Option<sweets_config::ShadowConfig>,
    corner_radius: sweets_config::CornerRadius,
    maximized_to_edges: bool,
    /// the whole-content opacity this appearance is presented with
    opacity: sweets_config::ViewOpacity,
    /// the factor a drag attenuates this appearance's backdrop effect by, and
    /// `OPAQUE` whenever no drag is carrying the view
    backdrop: sweets_config::ViewOpacity,
    /// how far this appearance's content is darkened, `NONE` while it holds
    /// focus. The backdrop effect's own alpha is never attenuated by this: the
    /// dim is one layer above the effect, so nothing reintroduces the sharp
    /// scene the effect replaced
    dim: opacity::DrawnDim,
}

impl PresentedAppearance {
    pub(super) fn new(
        decision: AppearanceDecision,
        blur: sweets_config::BlurConfig,
        blur_epoch: u64,
        corner_radius: sweets_config::CornerRadius,
        opacity: sweets_config::ViewOpacity,
        dim: sweets_config::ViewDim,
        shadow: Option<sweets_config::ShadowConfig>,
    ) -> Self {
        Self {
            decision,
            blur,
            blur_epoch,
            shadow,
            corner_radius,
            maximized_to_edges: false,
            opacity,
            backdrop: sweets_config::ViewOpacity::OPAQUE,
            dim: opacity::DrawnDim::from_config(dim),
        }
    }

    fn with_maximize_chrome(mut self, maximized_to_edges: bool) -> Self {
        self.maximized_to_edges = maximized_to_edges;
        if maximized_to_edges {
            self.corner_radius = sweets_config::CornerRadius::default();
            self.shadow = None;
        }
        self
    }

    pub(super) fn maximized_to_edges(self) -> bool {
        self.maximized_to_edges
    }

    /// the same appearance presented at a different drawn opacity
    pub(super) fn with_opacity(mut self, drawn: opacity::DrawnOpacity) -> Self {
        self.opacity = drawn.content;
        self.backdrop = drawn.backdrop;
        self.dim = drawn.dim;
        self
    }

    /// updates a held decision and its resolved opacity and dim
    pub(super) fn replace_decision(
        &mut self,
        decision: AppearanceDecision,
        opacity: sweets_config::ViewOpacity,
        dim: sweets_config::ViewDim,
    ) {
        self.decision = decision;
        self.opacity = opacity;
        self.dim = opacity::DrawnDim::from_config(dim);
    }

    pub(super) fn replace_blur(&mut self, blur: sweets_config::BlurConfig, blur_epoch: u64) {
        self.blur = blur;
        self.blur_epoch = blur_epoch;
    }

    /// adopts a reloaded shadow policy, which a held view takes at its source
    /// geometry without restarting the topology transaction
    pub(super) fn replace_shadow(&mut self, shadow: Option<sweets_config::ShadowConfig>) {
        self.shadow = shadow;
    }

    /// the dimmer this appearance's rules draw behind the view
    pub(super) fn dim_around(self) -> sweets_config::DimAround {
        self.decision.appearance.dim_around()
    }

    /// the shadow this appearance is presented with, absent when it casts none
    pub(super) fn shadow(self) -> Option<sweets_config::ShadowConfig> {
        self.shadow
    }

    pub(super) fn opacity(self) -> f32 {
        self.opacity.value()
    }

    /// the presented opacity as its validated type, for the backdrop rule
    pub(super) fn opacity_value(self) -> sweets_config::ViewOpacity {
        self.opacity
    }

    /// the drag attenuation this appearance's backdrop effects are drawn with
    pub(super) fn backdrop_attenuation(self) -> sweets_config::ViewOpacity {
        self.backdrop
    }

    /// the darkening this appearance's content is drawn under
    pub(super) fn dim(self) -> opacity::DrawnDim {
        self.dim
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

    pub(super) fn blur_finish(self) -> sweets_config::BlurFinish {
        self.blur.finish()
    }

    pub(super) fn visual_epoch(self) -> u64 {
        self.blur_epoch
            .wrapping_add(self.decision.generation().rotate_left(32))
    }

    pub(super) fn block_out(self) -> sweets_config::BlockOut {
        self.decision.block_out()
    }

    pub(super) fn corner_radius(self) -> sweets_config::CornerRadius {
        self.corner_radius
    }
}

impl AppearanceDecision {
    pub(super) fn generation(self) -> u64 {
        self.generation
    }

    /// the configured opacity while this view holds focus
    pub(super) fn opacity(self) -> f32 {
        self.appearance.opacity().value()
    }

    pub(super) fn opacity_value(
        self,
        state: sweets_config::OpacityState,
    ) -> sweets_config::ViewOpacity {
        self.appearance.opacity_for(state)
    }

    pub(super) fn dragged_opacity(self) -> Option<sweets_config::ViewOpacity> {
        self.appearance.dragged_opacity()
    }

    pub(super) fn fullscreen_opacity(self) -> Option<sweets_config::ViewOpacity> {
        self.appearance.fullscreen_opacity()
    }

    /// the configured darkening while another view holds focus
    pub(super) fn dim_inactive(self) -> ViewDim {
        self.appearance.dim_inactive()
    }

    pub(super) fn dim_value(self, state: DimState) -> ViewDim {
        self.appearance.dim_for(state)
    }

    pub(super) fn border(self) -> sweets_config::BorderOverride {
        self.appearance.border()
    }

    pub(super) fn border_width(self) -> Option<u16> {
        self.appearance.border().fixed_width()
    }

    pub(super) fn blur(self) -> Option<bool> {
        self.appearance.blur()
    }

    pub(super) fn blur_mode(self) -> Option<sweets_config::BlurMode> {
        self.appearance.blur_mode()
    }

    /// the drop-shadow force or veto this view's rules resolve
    pub(super) fn shadow(self) -> Option<bool> {
        self.appearance.shadow()
    }

    /// the idle-inhibition mode this view's rules resolve
    pub(super) fn idle_inhibit(self) -> sweets_config::IdleInhibitMode {
        self.appearance.idle_inhibit()
    }

    /// whether this view's rules keep it paced while it is drawn nowhere
    pub(super) fn render_unfocused(self) -> bool {
        self.appearance.render_unfocused()
    }

    /// Capture privacy resolved for this view.
    pub(super) fn block_out(self) -> sweets_config::BlockOut {
        self.appearance.block_out()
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

    fn draws_identically(self, other: Self) -> bool {
        self.appearance.draws_identically(other.appearance)
    }

    /// two decisions hand a capture the same content, which
    /// draws_identically deliberately normalizes away
    fn captures_identically(self, other: Self) -> bool {
        self.appearance.captures_identically(other.appearance)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct AppearanceUpdate {
    pub(crate) effective_changed: bool,
    pub(crate) visible_changed: bool,
    pub(crate) capture_changed: bool,
}

/// one mapped view's current policy targets, with no animation or renderer sample
pub(crate) struct ViewAppearanceSnapshot<'a> {
    pub(crate) id: ViewId,
    pub(crate) generation: u64,
    pub(crate) identity: Option<&'a ViewIdentity>,
    pub(crate) visually_focused: bool,
    pub(crate) dragged: bool,
    pub(crate) gaming_mode: bool,
    pub(crate) focused_opacity: f32,
    pub(crate) unfocused_opacity: f32,
    pub(crate) dragged_opacity: Option<f32>,
    pub(crate) opacity_target: f32,
    pub(crate) forced_opaque: bool,
    pub(crate) dim: f32,
    pub(crate) blur: sweets_config::BlurConfig,
    pub(crate) blur_rule: Option<bool>,
    pub(crate) blur_mode: sweets_config::BlurMode,
    pub(crate) border_width: u16,
    pub(crate) border_rule_width: Option<u16>,
    pub(crate) border_paint: sweets_config::BorderPaint,
    pub(crate) corner_radius: Option<sweets_config::CornerRadius>,
    pub(crate) shadow_rule: Option<bool>,
    pub(crate) shadow_enabled: bool,
    pub(crate) shadow_effective: Option<bool>,
}

impl ShellState {
    /// resolves the same mapped ID as ordinary window inspection. The identity
    /// remains borrowed until IPC projects its bounded strings
    pub(crate) fn view_appearance_snapshot(
        &self,
        number: u64,
    ) -> Option<ViewAppearanceSnapshot<'_>> {
        let id = self.desktop.mapped_view_id(number)?;
        let view = self.views.iter().find(|view| view.id() == id)?;
        let decision = view.appearance_decision();
        let focus = self.visually_focused_view();
        let target = self.desktop.target(id);
        Some(ViewAppearanceSnapshot {
            id,
            generation: decision.generation(),
            identity: view.appearance_identity(),
            visually_focused: focus == Some(id),
            dragged: self.desktop.dragged_view() == Some(id),
            gaming_mode: self.gaming_mode,
            focused_opacity: decision.opacity_value(OpacityState::FOCUSED).value(),
            unfocused_opacity: decision.opacity_value(OpacityState::UNFOCUSED).value(),
            dragged_opacity: decision.dragged_opacity().map(ViewOpacity::value),
            opacity_target: self.view_opacity_target(view, focus).value(),
            forced_opaque: view.opacity_override,
            dim: self.view_dim_target(view, focus).alpha(),
            blur: self.blur,
            blur_rule: decision.blur(),
            blur_mode: decision.blur_mode().unwrap_or(self.blur.mode()),
            border_width: self.desktop.border_width(id).clamp(0, i32::from(u16::MAX)) as u16,
            border_rule_width: decision.border_width(),
            border_paint: self.border_target_paint(id, Some(view), focus),
            corner_radius: target.map(|outer| self.effective_corner_radius(id, outer)),
            shadow_rule: decision.shadow(),
            shadow_enabled: self.shadow.enabled(),
            shadow_effective: target.map(|outer| {
                !self.desktop.is_maximized_to_edges(id)
                    && self
                        .view_shadow(id, outer, self.desktop.is_fullscreen(id))
                        .is_some()
            }),
        })
    }

    /// the appearance a transaction records as this view's target
    pub(super) fn current_presented_appearance(
        &self,
        view_id: ViewId,
        outer: LayoutRect,
    ) -> Option<PresentedAppearance> {
        self.target_appearance(
            view_id,
            outer,
            self.desktop.is_fullscreen(view_id),
            self.desktop.is_maximized_to_edges(view_id),
        )
    }

    /// resolves appearance using the cover policy captured for this round
    pub(super) fn target_appearance(
        &self,
        view_id: ViewId,
        outer: LayoutRect,
        fullscreen: bool,
        maximized_to_edges: bool,
    ) -> Option<PresentedAppearance> {
        let view = self.views.iter().find(|view| view.id() == view_id)?;
        let visually_focused = self.visually_focused_view();
        let opacity = self.view_opacity_for(
            view,
            OpacityState::new(
                visually_focused == Some(view_id),
                self.desktop.dragged_view() == Some(view_id),
                fullscreen,
            ),
        );
        Some(
            PresentedAppearance::new(
                view.appearance_decision(),
                self.blur,
                self.blur_epoch,
                self.corner_radius_for(view_id, outer, fullscreen),
                opacity,
                self.view_dim_for(
                    view,
                    DimState::new(visually_focused == Some(view_id), fullscreen),
                ),
                self.view_shadow(view_id, outer, fullscreen),
            )
            .with_maximize_chrome(maximized_to_edges),
        )
    }

    /// the shadow policy one view is drawn with, absent when it casts none
    fn view_shadow(
        &self,
        view_id: ViewId,
        presented_outer: LayoutRect,
        fullscreen: bool,
    ) -> Option<sweets_config::ShadowConfig> {
        if fullscreen
            || self
                .desktop
                .smart_gaps_suppress_corner_radius(view_id, presented_outer)
        {
            return None;
        }
        let rule = self
            .views
            .iter()
            .find(|view| view.id() == view_id)
            .and_then(|view| view.appearance_decision().shadow());
        shadow::draws(self.shadow, rule, self.desktop.is_floating(view_id)).then_some(self.shadow)
    }

    /// the dimmer one view draws behind it, which only a floating view that
    /// does not cover its output may ask for
    pub(super) fn view_dim_around(
        &self,
        view_id: ViewId,
        appearance: PresentedAppearance,
        output_name: &str,
        special: bool,
    ) -> Option<super::DimAroundRequest> {
        let dim = appearance.dim_around();
        dim.color()?;
        if !self.desktop.is_floating(view_id)
            || self.desktop.is_fullscreen(view_id)
            || self.desktop.is_maximized(view_id)
        {
            return None;
        }
        let bounds = self.desktop.output_bounds(output_name)?;
        super::DimAroundRequest::new(dim, output_name, bounds, special)
    }

    pub(super) fn view_block_out(&self, view_id: ViewId) -> sweets_config::BlockOut {
        self.views
            .iter()
            .find(|view| view.id() == view_id)
            .map(|view| view.appearance_decision().block_out())
            .or_else(|| {
                self.presented_appearance_for(view_id)
                    .map(PresentedAppearance::block_out)
            })
            .unwrap_or_default()
    }

    pub(super) fn presented_appearance(&self, view: &View) -> PresentedAppearance {
        self.presented_appearance_for(view.id())
            .unwrap_or_else(|| {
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
                    sweets_config::ViewOpacity::OPAQUE,
                    sweets_config::ViewDim::NONE,
                    self.desktop.target(view.id()).and_then(|outer| {
                        self.view_shadow(view.id(), outer, self.desktop.is_fullscreen(view.id()))
                    }),
                )
                .with_maximize_chrome(self.desktop.is_maximized_to_edges(view.id()))
            })
            .with_opacity(self.drawn_opacity(view))
    }

    pub(crate) fn global_protocol_blur(&self) -> Option<super::SceneProtocolBlur> {
        self.blur.enabled().then_some(super::SceneProtocolBlur {
            snapshot_alpha: None,
            mode: self.blur.mode(),
            strength: self.blur.strength(),
            finish: self.blur.finish(),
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
        let special_blur_changed = self.special_blur
            && self.presented_special_output().is_some()
            && (old.enabled() != config.enabled()
                || (old.enabled()
                    && (old.strength() != config.strength() || old.finish() != config.finish())));
        let visible_changed = visible_changed || special_blur_changed;
        self.blur = config;
        self.blur_epoch = self.blur_epoch.wrapping_add(1);
        let ids = self.views.iter().map(View::id).collect::<Vec<_>>();
        let epoch = self.blur_epoch;
        for id in ids {
            self.replace_presented_appearance_blur(id, config, epoch);
        }
        visible_changed
    }

    pub(crate) fn global_shadow(&self) -> sweets_config::ShadowConfig {
        self.shadow
    }

    pub(crate) fn replace_shadow_config(&mut self, config: sweets_config::ShadowConfig) -> bool {
        if self.shadow == config {
            return false;
        }
        let resolved = |state: &Self| {
            state
                .views
                .iter()
                .filter_map(|view| {
                    let id = view.id();
                    let (outer, _) = state.presented_target(id)?;
                    let maximized_to_edges = state.presented_appearance_for(id).map_or_else(
                        || state.desktop.is_maximized_to_edges(id),
                        PresentedAppearance::maximized_to_edges,
                    );
                    let shadow = if maximized_to_edges {
                        None
                    } else {
                        state.view_shadow(id, outer, state.visually_fullscreen(id))
                    };
                    Some((id, shadow))
                })
                .collect::<Vec<_>>()
        };
        let before = resolved(self);
        self.shadow = config;
        let after = resolved(self);
        for (view_id, shadow) in &after {
            self.replace_presented_appearance_shadow(*view_id, *shadow);
        }
        before != after
    }

    pub(crate) fn replace_appearance_rules(
        &mut self,
        generation: u64,
        rules: &[WindowRule],
    ) -> AppearanceUpdate {
        let next = AppearanceRuleSet::new(generation, self.window, rules);
        let resolved = self
            .views
            .iter()
            .enumerate()
            .filter_map(|(index, view)| {
                let identity = view.appearance_identity()?;
                Some((index, next.resolve(identity)))
            })
            .collect::<Vec<_>>();

        let mut update = AppearanceUpdate::default();
        let mut updated = Vec::new();
        for (index, decision) in &resolved {
            let current = self.views[*index].appearance_decision();
            update.capture_changed |= !current.captures_identically(*decision);
            if current.draws_identically(*decision) {
                continue;
            }
            update.effective_changed = true;
            update.visible_changed |= self.presented_target(self.views[*index].id()).is_some();
        }
        let geometry_changed = resolved.iter().any(|(index, decision)| {
            self.views[*index].appearance_decision().border_width() != decision.border_width()
        });
        if geometry_changed {
            self.capture_resize_presentation();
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
                    unfocused_opacity = decision.opacity_value(OpacityState::UNFOCUSED).value(),
                    dragged_opacity = ?decision.dragged_opacity().map(ViewOpacity::value),
                    fullscreen_opacity = ?decision.fullscreen_opacity().map(ViewOpacity::value),
                    dim_inactive = ?decision.dim_inactive(),
                    dim_around = ?decision.appearance.dim_around().color(),
                    border_width = ?decision.border_width(),
                    border_focused = decision.border().focused().is_some(),
                    border_unfocused = decision.border().unfocused().is_some(),
                    border_urgent = decision.border().urgent().is_some(),
                    border_unresponsive = decision.border().unresponsive().is_some(),
                    popup_opacity = decision.popup_opacity(),
                    popup_blur = ?decision.popup_blur(),
                    popup_blur_mode = ?decision.popup_blur_mode(),
                    popup_corner_radius = ?decision.popup_corner_radius(),
                    idle_inhibit = decision.idle_inhibit().as_str(),
                    render_unfocused = decision.render_unfocused(),
                    block_out_from = decision.block_out().from.as_str(),
                    block_out_style = ?decision.block_out().style,
                    "updated live view appearance"
                );
            }
            if view
                .appearance_decision()
                .opacity_value(OpacityState::FOCUSED)
                != decision.opacity_value(OpacityState::FOCUSED)
                || view
                    .appearance_decision()
                    .opacity_value(OpacityState::UNFOCUSED)
                    != decision.opacity_value(OpacityState::UNFOCUSED)
                || view.appearance_decision().dragged_opacity() != decision.dragged_opacity()
                || view.appearance_decision().fullscreen_opacity() != decision.fullscreen_opacity()
                || view.appearance_decision().dim_inactive() != decision.dim_inactive()
            {
                view.opacity_fade.forget();
            }
            // the same rule one family over: the border crossfade paces a
            // focus change, and a reload is not one
            if view.appearance_decision().border() != decision.border() {
                view.border_fade.forget();
            }
            view.set_appearance_decision(decision);
            updated.push((index, view.id(), decision));
        }
        let visually_focused = self.visually_focused_view();
        for (index, view_id, decision) in updated {
            let opacity = self.view_opacity_target(&self.views[index], visually_focused);
            let dim = self.modal_dim_target(
                view_id,
                decision.dim_value(self.dim_state_for(view_id, visually_focused)),
            );
            self.replace_presented_appearance_decision(view_id, decision, opacity, dim);
            if geometry_changed {
                self.desktop
                    .set_rule_border_width(view_id, decision.border_width());
            }
        }
        if geometry_changed {
            self.stage_resize_transaction();
            if self.sync_toplevel_configures() {
                self.reconfigure_popups_for_output();
            }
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
    sweets_config::BlurFinish,
)> {
    if !global.enabled() || appearance.blur() != Some(true) {
        return None;
    }
    let mode = appearance.blur_mode().unwrap_or(global.mode());
    Some((mode, global.strength(), global.finish()))
}

fn effective_popup_blur(
    global: sweets_config::BlurConfig,
    appearance: AppearanceDecision,
) -> Option<(
    sweets_config::BlurMode,
    sweets_config::BlurStrength,
    sweets_config::BlurFinish,
)> {
    if !global.enabled() || appearance.popup_blur() != Some(true) {
        return None;
    }
    let mode = appearance
        .popup_blur_mode()
        .or_else(|| appearance.blur_mode())
        .unwrap_or(global.mode());
    Some((mode, global.strength(), global.finish()))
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

        let first =
            AppearanceRuleSet::new(3, first.window(), first.window_rules()).resolve(&identity);
        let second =
            AppearanceRuleSet::new(4, second.window(), second.window_rules()).resolve(&identity);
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
            AppearanceRuleSet::new(1, initial.window(), initial.window_rules()).resolve(&identity),
            initial.blur(),
            4,
            sweets_config::CornerRadius::uniform(12),
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
        );

        let replaced = AppearanceRuleSet::new(2, replacement.window(), replacement.window_rules())
            .resolve(&identity);
        held.replace_decision(
            replaced,
            replaced.opacity_value(sweets_config::OpacityState::FOCUSED),
            replaced.dim_value(sweets_config::DimState::default()),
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
            AppearanceRuleSet::new(1, config.window(), config.window_rules()).resolve(&identity),
            config.blur(),
            1,
            Default::default(),
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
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
            AppearanceRuleSet::new(1, config.window(), config.window_rules()).resolve(&identity),
            config.blur(),
            1,
            Default::default(),
            sweets_config::ViewOpacity::OPAQUE,
            sweets_config::ViewDim::NONE,
            None,
        );

        assert!(!appearance.popup_protocol_blur_enabled());
        assert!(!appearance.forced_popup_blur());
    }
}
