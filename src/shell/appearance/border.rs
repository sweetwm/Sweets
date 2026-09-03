use std::time::Duration;

use smithay::backend::renderer::Color32F;

use crate::animation::Timeline;
use crate::desktop::ViewId;

use crate::shell::ShellState;

/// One view's drawn border colour, and the crossfade carrying it to a new one
#[derive(Debug, Default)]
pub(in crate::shell) struct BorderFade {
    sample: Option<[f32; 4]>,
    live: Option<LiveFade>,
}

#[derive(Debug)]
struct LiveFade {
    from: [f32; 4],
    to: [f32; 4],
    timeline: Timeline,
}

impl BorderFade {
    /// Advances to `sampled_at`, starting or retargeting toward `target`
    pub(in crate::shell) fn prepare(
        &mut self,
        target: [f32; 4],
        sampled_at: Duration,
        master_enabled: bool,
        spec: sweets_config::AnimationSpec,
    ) -> bool {
        let Some(sample) = self.sample else {
            self.sample = Some(target);
            return false;
        };
        if self.live.as_ref().is_none_or(|live| live.to != target) {
            // A reversal resumes from the colour on screen rather than from a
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
        self.sample = Some(blend(
            live.from,
            live.to,
            live.timeline.bounded_progress(sampled_at),
        ));
        true
    }

    pub(in crate::shell) const fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// Jumps to the target and stops, for the degraded recovery every visual
    /// transition takes when the desktop must stop animating
    pub(in crate::shell) fn settle(&mut self) -> bool {
        let Some(live) = self.live.take() else {
            return false;
        };
        self.sample = Some(live.to);
        true
    }

    /// Forgets the observed colour so the next turn adopts the new one whole
    pub(in crate::shell) fn forget(&mut self) {
        *self = Self::default();
    }

    fn color(&self, resolved: Color32F) -> Color32F {
        self.sample.map_or(resolved, Color32F::from)
    }
}

/// Straight per-channel interpolation, in the space the colours are written in
fn blend(from: [f32; 4], to: [f32; 4], progress: f64) -> [f32; 4] {
    let progress = progress as f32;
    std::array::from_fn(|channel| {
        let (from, to) = (from[channel], to[channel]);
        (from + (to - from) * progress).clamp(0.0, 1.0)
    })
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

    /// The colour to draw this view's border with right now
    pub(in crate::shell) fn border_color(
        &self,
        id: ViewId,
        visually_focused: Option<ViewId>,
    ) -> Color32F {
        let resolved = Color32F::from(
            resolved_border_color(
                self.border,
                visually_focused == Some(id),
                self.desktop.is_urgent(id),
            )
            .as_f32(),
        );
        self.views
            .iter()
            .find(|view| view.id() == id)
            .map_or(resolved, |view| view.border_fade.color(resolved))
    }

    /// Advances every live border crossfade, once per compositor turn
    pub(crate) fn prepare_border_frame(&mut self, sampled_at: Duration) -> bool {
        let visually_focused = self.visually_focused_view();
        let master_enabled = self.animations.enabled();
        let spec = self.animations.border();
        let border = self.border;
        let Self { views, desktop, .. } = self;
        let mut live = false;
        for view in views.iter_mut() {
            let id = view.id();
            let target =
                resolved_border_color(border, visually_focused == Some(id), desktop.is_urgent(id))
                    .as_f32();
            live |= view
                .border_fade
                .prepare(target, sampled_at, master_enabled, spec);
        }
        live
    }

    pub(crate) fn accept_border_frame(&self) -> bool {
        self.views.iter().any(|view| view.border_fade.is_live())
    }

    pub(crate) fn settle_border_fades(&mut self) -> bool {
        self.views
            .iter_mut()
            .fold(false, |settled, view| settled | view.border_fade.settle())
    }

    pub(in crate::shell) fn forget_border_fades(&mut self) {
        for view in &mut self.views {
            view.border_fade.forget();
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

pub(in crate::shell) fn resolved_border_color(
    config: sweets_config::BorderConfig,
    focused: bool,
    urgent: bool,
) -> sweets_config::Rgba {
    if focused {
        config.focused()
    } else if urgent {
        config.urgent()
    } else {
        config.unfocused()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::BorderFade;
    use crate::desktop::DesktopState;

    const FOCUSED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const UNFOCUSED: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    fn spec(milliseconds: u16) -> sweets_config::AnimationSpec {
        let source = format!(
            "sweets.animations({{ enabled = true, border = {{ duration = {milliseconds} }} }})"
        );
        sweets_config::load_source(std::path::Path::new("/test/border.lua"), source.as_bytes())
            .expect("the test animation configuration must load")
            .animations()
            .border()
    }

    /// A window must show its focus state from the first frame it is drawn
    #[test]
    fn the_first_observation_takes_its_colour_whole() {
        let mut fade = BorderFade::default();
        assert!(!fade.prepare(FOCUSED, Duration::ZERO, true, spec(160)));
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(FOCUSED));
    }

    #[test]
    fn a_changed_target_crossfades_and_then_stops() {
        let mut fade = BorderFade::default();
        fade.prepare(FOCUSED, Duration::ZERO, true, spec(160));

        assert!(fade.prepare(UNFOCUSED, Duration::ZERO, true, spec(160)));
        assert!(fade.is_live());
        let midpoint = fade
            .prepare(UNFOCUSED, Duration::from_millis(80), true, spec(160))
            .then(|| fade.sample.expect("a live fade has a sample"))
            .expect("the fade is still running at its midpoint");
        // Between the two colours on both moving channels, and at neither end.
        assert!(midpoint[0] > 0.0 && midpoint[0] < 1.0, "{midpoint:?}");
        assert!(midpoint[2] > 0.0 && midpoint[2] < 1.0, "{midpoint:?}");

        assert!(!fade.prepare(UNFOCUSED, Duration::from_millis(160), true, spec(160)));
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(UNFOCUSED));
    }

    #[test]
    fn a_reversal_resumes_from_the_drawn_colour() {
        let mut fade = BorderFade::default();
        fade.prepare(FOCUSED, Duration::ZERO, true, spec(160));
        fade.prepare(UNFOCUSED, Duration::ZERO, true, spec(160));
        fade.prepare(UNFOCUSED, Duration::from_millis(80), true, spec(160));
        let reversed_from = fade.sample.expect("a live fade has a sample");

        assert!(fade.prepare(FOCUSED, Duration::from_millis(80), true, spec(160)));
        assert_eq!(fade.sample, Some(reversed_from));
        assert!(!fade.prepare(FOCUSED, Duration::from_millis(240), true, spec(160)));
        assert_eq!(fade.sample, Some(FOCUSED));
    }

    #[test]
    fn a_disabled_family_changes_colour_without_a_fade() {
        for (master, milliseconds) in [(false, 160), (true, 0)] {
            let mut fade = BorderFade::default();
            fade.prepare(FOCUSED, Duration::ZERO, master, spec(milliseconds));
            assert!(!fade.prepare(UNFOCUSED, Duration::ZERO, master, spec(milliseconds)));
            assert!(!fade.is_live());
            assert_eq!(fade.sample, Some(UNFOCUSED));
        }
    }

    #[test]
    fn settling_reaches_the_target_and_forgetting_drops_the_observation() {
        let mut fade = BorderFade::default();
        fade.prepare(FOCUSED, Duration::ZERO, true, spec(160));
        fade.prepare(UNFOCUSED, Duration::ZERO, true, spec(160));
        assert!(fade.settle());
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(UNFOCUSED));
        assert!(!fade.settle());

        fade.forget();
        assert_eq!(fade.sample, None);
        assert!(!fade.prepare(FOCUSED, Duration::from_millis(300), true, spec(160)));
        assert_eq!(fade.sample, Some(FOCUSED));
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
    fn focused_color_takes_precedence_over_urgent() {
        let config = sweets_config::BorderConfig::default();
        assert_eq!(
            super::resolved_border_color(config, true, true),
            config.focused()
        );
        assert_eq!(
            super::resolved_border_color(config, false, true),
            config.urgent()
        );
        assert_eq!(
            super::resolved_border_color(config, false, false),
            config.unfocused()
        );
    }
}
