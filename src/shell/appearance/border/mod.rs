mod fill;

use std::time::Duration;

use crate::animation::Timeline;
use crate::desktop::{DesktopState, ViewId};

use crate::shell::ShellState;

pub(crate) use fill::{BorderFill, premultiplied};

/// one view's drawn border paint, and the crossfade carrying it to a new one
#[derive(Debug, Default)]
pub(in crate::shell) struct BorderFade {
    sample: Option<BorderFill>,
    live: Option<LiveFade>,
}

#[derive(Debug)]
struct LiveFade {
    from: BorderFill,
    to: BorderFill,
    timeline: Timeline,
}

impl BorderFade {
    /// advances to `sampled_at`, starting or retargeting toward `target`
    pub(in crate::shell) fn prepare(
        &mut self,
        target: BorderFill,
        sampled_at: Duration,
        master_enabled: bool,
        spec: sweets_config::AnimationSpec,
    ) -> bool {
        let Some(sample) = self.sample else {
            self.sample = Some(target);
            return false;
        };
        if self.live.as_ref().is_none_or(|live| live.to != target) {
            // a reversal resumes from the colour on screen rather than from a
            // fresh endpoint, so focus moving away and back does not jump
            self.live = (sample != target)
                .then(|| Timeline::from_config(master_enabled, 0.0, 1.0, sampled_at, spec))
                .transpose()
                .ok()
                .flatten()
                .flatten()
                .map(|timeline| LiveFade {
                    from: sample,
                    to: target,
                    timeline,
                });
        }
        let Some(live) = self.live.as_ref() else {
            self.sample = Some(target);
            return false;
        };
        if live.timeline.is_done(sampled_at) {
            self.sample = Some(live.to);
            self.live = None;
            return false;
        }
        self.sample = Some(
            live.from
                .blend(live.to, live.timeline.bounded_progress(sampled_at) as f32),
        );
        true
    }

    pub(in crate::shell) const fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// jumps to the target and stops, for the degraded recovery every visual
    /// transition takes when the desktop must stop animating
    pub(in crate::shell) fn settle(&mut self) -> bool {
        let Some(live) = self.live.take() else {
            return false;
        };
        self.sample = Some(live.to);
        true
    }

    /// forgets the observed colour so the next turn adopts the new one whole
    pub(in crate::shell) fn forget(&mut self) {
        *self = Self::default();
    }

    pub(in crate::shell) fn fill(&self, resolved: BorderFill) -> BorderFill {
        self.sample.unwrap_or(resolved)
    }
}

impl ShellState {
    pub(in crate::shell) fn visually_focused_view(&self) -> Option<ViewId> {
        resolved_visual_focus(
            self.desktop.focused(),
            self.presented_focus(),
            self.outgoing_of(crate::shell::OutgoingKind::is_closing)
                .map(|closing| (closing.view_id(), closing.holds_visual_focus())),
        )
    }

    /// the paint to draw this view's border with right now
    pub(in crate::shell) fn border_fill(
        &self,
        id: ViewId,
        visually_focused: Option<ViewId>,
        output: &str,
    ) -> BorderFill {
        let view = self.views.iter().find(|view| view.id() == id);
        let resolved =
            BorderFill::from_config(self.border_target_paint(id, view, visually_focused));
        view.map_or(resolved, |view| view.border_fade.fill(resolved))
            .on_monitor(|| self.desktop.output_bounds(output))
    }

    /// border paint selected by policy, before its animation crossfade
    pub(in crate::shell) fn border_target_paint(
        &self,
        id: ViewId,
        view: Option<&crate::shell::View>,
        visually_focused: Option<ViewId>,
    ) -> sweets_config::BorderPaint {
        resolved_border_paint(
            self.border,
            view.map(|view| view.appearance_decision().border())
                .unwrap_or_default(),
            border_facts(
                &self.desktop,
                &self.captured_views,
                id,
                visually_focused == Some(id),
                view.is_some_and(|view| view.unresponsive),
            ),
        )
    }

    /// the paint to draw this view's shadow with right now
    pub(in crate::shell) fn shadow_fill(
        &self,
        id: ViewId,
        visually_focused: Option<ViewId>,
        output: &str,
    ) -> BorderFill {
        let resolved = BorderFill::from_config(self.shadow.paint_for(visually_focused == Some(id)));
        self.views
            .iter()
            .find(|view| view.id() == id)
            .map_or(resolved, |view| view.shadow_fade.fill(resolved))
            .on_monitor(|| self.desktop.output_bounds(output))
    }

    /// advances every live border and shadow crossfade, once per compositor
    /// turn. The two are one focus change on one timeline, so a second clock
    /// over the same change could only ever disagree with the first
    pub(crate) fn prepare_border_frame(
        &mut self,
        sampled_at: Duration,
        captured_views: &[ViewId],
    ) -> bool {
        self.captured_views.clear();
        self.captured_views.extend_from_slice(captured_views);
        let visually_focused = self.visually_focused_view();
        let master_enabled = self.animations.enabled();
        let spec = self.animations.border();
        let border = self.border;
        let shadow = self.shadow;
        let Self { views, desktop, .. } = self;
        let mut live = false;
        for view in views.iter_mut() {
            let id = view.id();
            let focused = visually_focused == Some(id);
            let target = BorderFill::from_config(resolved_border_paint(
                border,
                view.appearance_decision().border(),
                border_facts(desktop, captured_views, id, focused, view.unresponsive),
            ));
            live |= view
                .border_fade
                .prepare(target, sampled_at, master_enabled, spec);
            if shadow.draws_nothing() {
                view.shadow_fade.forget();
            } else {
                live |= view.shadow_fade.prepare(
                    BorderFill::from_config(shadow.paint_for(focused)),
                    sampled_at,
                    master_enabled,
                    spec,
                );
            }
        }
        live | self.prepare_tab_frame(sampled_at)
    }

    pub(crate) fn accept_border_frame(&self) -> bool {
        self.views
            .iter()
            .any(|view| view.border_fade.is_live() || view.shadow_fade.is_live())
            || self.tab_fades_live()
    }

    pub(crate) fn settle_border_fades(&mut self) -> bool {
        self.settle_tab_fades()
            | self.views.iter_mut().fold(false, |settled, view| {
                settled | view.border_fade.settle() | view.shadow_fade.settle()
            })
    }

    pub(in crate::shell) fn forget_border_fades(&mut self) {
        self.forget_tab_fades();
        for view in &mut self.views {
            view.border_fade.forget();
            view.shadow_fade.forget();
        }
    }
}

fn resolved_visual_focus(
    current: Option<ViewId>,
    presented: Option<Option<ViewId>>,
    closing: impl Iterator<Item = (ViewId, bool)>,
) -> Option<ViewId> {
    closing
        .filter_map(|(view, held_focus)| held_focus.then_some(view))
        .next()
        .or_else(|| presented.unwrap_or(current))
}

fn border_facts(
    desktop: &DesktopState,
    captured_views: &[ViewId],
    id: ViewId,
    focused: bool,
    unresponsive: bool,
) -> sweets_config::BorderFacts {
    sweets_config::BorderFacts {
        focused,
        urgent: desktop.is_urgent(id),
        unresponsive,
        captured: captured_views.contains(&id),
        pinned: desktop.is_pinned(id),
        above: desktop.stacking_class(id) == crate::desktop::StackingClass::Above,
    }
}

/// a matching rule's paint for this state wins over the global one and a
/// rule naming only one state leaves the others inherited
fn resolved_border_paint(
    config: sweets_config::BorderConfig,
    overlay: sweets_config::BorderOverride,
    facts: sweets_config::BorderFacts,
) -> sweets_config::BorderPaint {
    let state = sweets_config::BorderState::resolve(facts, |state| {
        overlay
            .paint_for(state)
            .or(config.paint_for(state))
            .is_some()
    });
    overlay
        .paint_for(state)
        .or(config.paint_for(state))
        .unwrap_or_else(|| config.unfocused())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{BorderFade, BorderFill};
    use crate::desktop::DesktopState;
    use smithay::backend::renderer::Color32F;
    use sweets_config::BorderFacts;

    fn focused() -> BorderFill {
        BorderFill::solid(Color32F::new(1.0, 0.0, 0.0, 1.0))
    }

    fn unfocused() -> BorderFill {
        BorderFill::solid(Color32F::new(0.0, 0.0, 1.0, 1.0))
    }

    fn spec(milliseconds: u16) -> sweets_config::AnimationSpec {
        let source = format!(
            "sweets.animations({{ enabled = true, border = {{ duration = {milliseconds} }} }})"
        );
        sweets_config::load_source(std::path::Path::new("/test/border.lua"), source.as_bytes())
            .expect("the test animation configuration must load")
            .animations()
            .border()
    }

    /// a window must show its focus state from the first frame it is drawn
    #[test]
    fn the_first_observation_takes_its_colour_whole() {
        let mut fade = BorderFade::default();
        assert!(!fade.prepare(focused(), Duration::ZERO, true, spec(160)));
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(focused()));
    }

    #[test]
    fn a_changed_target_crossfades_and_then_stops() {
        let mut fade = BorderFade::default();
        fade.prepare(focused(), Duration::ZERO, true, spec(160));

        assert!(fade.prepare(unfocused(), Duration::ZERO, true, spec(160)));
        assert!(fade.is_live());
        let midpoint = fade
            .prepare(unfocused(), Duration::from_millis(80), true, spec(160))
            .then(|| fade.sample.expect("a live fade has a sample"))
            .expect("the fade is still running at its midpoint");
        // between the two colours on both moving channels, and at neither end.
        let midpoint = midpoint.stops()[0];
        assert!(midpoint[0] > 0.0 && midpoint[0] < 1.0, "{midpoint:?}");
        assert!(midpoint[2] > 0.0 && midpoint[2] < 1.0, "{midpoint:?}");

        assert!(!fade.prepare(unfocused(), Duration::from_millis(160), true, spec(160)));
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(unfocused()));
    }

    #[test]
    fn a_reversal_resumes_from_the_drawn_colour() {
        let mut fade = BorderFade::default();
        fade.prepare(focused(), Duration::ZERO, true, spec(160));
        fade.prepare(unfocused(), Duration::ZERO, true, spec(160));
        fade.prepare(unfocused(), Duration::from_millis(80), true, spec(160));
        let reversed_from = fade.sample.expect("a live fade has a sample");

        assert!(fade.prepare(focused(), Duration::from_millis(80), true, spec(160)));
        assert_eq!(fade.sample, Some(reversed_from));
        assert!(!fade.prepare(focused(), Duration::from_millis(240), true, spec(160)));
        assert_eq!(fade.sample, Some(focused()));
    }

    #[test]
    fn a_disabled_family_changes_colour_without_a_fade() {
        for (master, milliseconds) in [(false, 160), (true, 0)] {
            let mut fade = BorderFade::default();
            fade.prepare(focused(), Duration::ZERO, master, spec(milliseconds));
            assert!(!fade.prepare(unfocused(), Duration::ZERO, master, spec(milliseconds)));
            assert!(!fade.is_live());
            assert_eq!(fade.sample, Some(unfocused()));
        }
    }

    #[test]
    fn settling_reaches_the_target_and_forgetting_drops_the_observation() {
        let mut fade = BorderFade::default();
        fade.prepare(focused(), Duration::ZERO, true, spec(160));
        fade.prepare(unfocused(), Duration::ZERO, true, spec(160));
        assert!(fade.settle());
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(unfocused()));
        assert!(!fade.settle());

        fade.forget();
        assert_eq!(fade.sample, None);
        assert!(!fade.prepare(focused(), Duration::from_millis(300), true, spec(160)));
        assert_eq!(fade.sample, Some(focused()));
    }

    #[test]
    fn close_snapshot_holds_visual_focus_until_presentation_settles() {
        let mut desktop = DesktopState::default();
        let closing = desktop
            .create_view(false)
            .expect("test view identifier must fit");
        let survivor = desktop
            .create_view(false)
            .expect("test view identifier must fit");

        assert_eq!(
            super::resolved_visual_focus(Some(survivor), None, [(closing, true)].into_iter()),
            Some(closing)
        );
        assert_eq!(
            super::resolved_visual_focus(Some(survivor), Some(Some(closing)), std::iter::empty()),
            Some(closing)
        );
        assert_eq!(
            super::resolved_visual_focus(Some(survivor), None, [(closing, false)].into_iter()),
            Some(survivor)
        );
    }

    #[test]
    fn focused_paint_takes_precedence_over_urgent() {
        let config = sweets_config::BorderConfig::default();
        let none = sweets_config::BorderOverride::default();
        assert_eq!(
            super::resolved_border_paint(
                config,
                none,
                BorderFacts {
                    focused: true,
                    urgent: true,
                    ..Default::default()
                }
            ),
            config.focused()
        );
        assert_eq!(
            super::resolved_border_paint(
                config,
                none,
                BorderFacts {
                    urgent: true,
                    ..Default::default()
                }
            ),
            config.urgent()
        );
        assert_eq!(
            super::resolved_border_paint(config, none, BorderFacts::default()),
            config.unfocused()
        );
    }

    /// a rule naming one state leaves every other state inherited, which is
    /// what separates the border from opacity, where a scalar sets them all
    #[test]
    fn a_rule_paint_overrides_only_the_state_it_names() {
        let config = sweets_config::BorderConfig::default();
        let overlay = rule_border(
            "sweets.window_rule({ app_id = \"a\", border = { focused = \"#00ff00\" } })",
        );
        assert_eq!(
            super::resolved_border_paint(
                config,
                overlay,
                BorderFacts {
                    focused: true,
                    ..Default::default()
                }
            )
            .stops()[0]
                .as_f32(),
            [0.0, 1.0, 0.0, 1.0]
        );
        assert_eq!(
            super::resolved_border_paint(config, overlay, BorderFacts::default()),
            config.unfocused()
        );
        assert_eq!(
            super::resolved_border_paint(
                config,
                overlay,
                BorderFacts {
                    urgent: true,
                    ..Default::default()
                }
            ),
            config.urgent()
        );
    }

    #[test]
    fn live_markers_follow_precedence_and_absent_paints_fall_through() {
        let source = br##"sweets.border({
            unfocused = "#111111", focused = "#222222", urgent = "#333333",
            unresponsive = "#444444", pinned = "#555555",
            above = "#666666", captured = "#777777",
        })"##;
        let config =
            sweets_config::load_source(std::path::Path::new("/test/border-markers.lua"), source)
                .expect("marker paints must load");
        let border = *config.border();
        let none = sweets_config::BorderOverride::default();
        let mut facts = BorderFacts {
            focused: true,
            urgent: true,
            unresponsive: true,
            captured: true,
            pinned: true,
            above: true,
        };
        let mut observed = Vec::new();
        for step in 0..7 {
            observed.push(super::resolved_border_paint(border, none, facts));
            match step {
                0 => facts.unresponsive = false,
                1 => facts.captured = false,
                2 => facts.focused = false,
                3 => facts.urgent = false,
                4 => facts.pinned = false,
                5 => facts.above = false,
                _ => {}
            }
        }
        assert_eq!(
            observed,
            [
                border.unresponsive(),
                border.captured().expect("configured captured paint"),
                border.focused(),
                border.urgent(),
                border.pinned().expect("configured pinned paint"),
                border.above().expect("configured above paint"),
                border.unfocused(),
            ]
        );

        let default = sweets_config::BorderConfig::default();
        assert_eq!(
            super::resolved_border_paint(
                default,
                none,
                BorderFacts {
                    captured: true,
                    pinned: true,
                    above: true,
                    ..Default::default()
                }
            ),
            default.unfocused()
        );
        let overlay = rule_border(
            "sweets.window_rule({ app_id = \"a\", border = { captured = \"#abcdef\" } })",
        );
        assert_eq!(
            super::resolved_border_paint(
                default,
                overlay,
                BorderFacts {
                    captured: true,
                    ..Default::default()
                }
            ),
            overlay.captured().expect("configured captured paint")
        );
    }

    /// the three-level chain: a rule wins over the layout style, which wins
    /// over the global width
    #[test]
    fn a_rule_width_is_authoritative_in_either_direction() {
        assert_eq!(
            rule_border("sweets.window_rule({ app_id = \"a\", border = false })").fixed_width(),
            Some(0)
        );
        assert_eq!(
            rule_border("sweets.window_rule({ app_id = \"a\", border = { width = 6 } })")
                .fixed_width(),
            Some(6)
        );
        // `true` restores the inherited width rather than pinning one
        assert_eq!(
            rule_border("sweets.window_rule({ app_id = \"a\", border = true })").fixed_width(),
            None
        );
        assert_eq!(
            rule_border(
                "sweets.window_rule({ app_id = \"a\", border = { unfocused = \"#111111\" } })"
            )
            .fixed_width(),
            None
        );
    }

    fn rule_border(source: &str) -> sweets_config::BorderOverride {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/border-rule.lua"),
            source.as_bytes(),
        )
        .expect("the test rule must load");
        let identity = sweets_config::ViewIdentity::xdg(Some("a".to_owned()), None, false, false);
        sweets_config::resolve_view_appearance(config.window(), config.window_rules(), &identity)
            .border()
    }
}
