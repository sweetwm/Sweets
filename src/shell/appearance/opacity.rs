use std::time::Duration;

use sweets_config::{OpacityState, ViewOpacity};

use crate::{animation::Timeline, desktop::ViewId};

use crate::shell::{ShellState, View};

/// One view's drawn whole-content opacity, and the crossfade carrying it to a
/// new one
#[derive(Debug, Default)]
pub(in crate::shell) struct OpacityFade {
    sample: Option<ViewOpacity>,
    live: Option<LiveFade>,
}

#[derive(Debug)]
struct LiveFade {
    from: f32,
    to: ViewOpacity,
    timeline: Timeline,
}

impl OpacityFade {
    /// Advances to `sampled_at`, starting or retargeting toward `target`
    pub(in crate::shell) fn prepare(
        &mut self,
        target: ViewOpacity,
        sampled_at: Duration,
        master_enabled: bool,
        spec: sweets_config::AnimationSpec,
    ) -> bool {
        let Some(sample) = self.sample else {
            self.sample = Some(target);
            return false;
        };
        if self.live.as_ref().is_none_or(|live| live.to != target) {
            // A reversal resumes from the opacity on screen rather than from a
            // fresh endpoint, so focus moving away and back does not jump
            self.live = (sample != target)
                .then(|| Timeline::from_config(master_enabled, 0.0, 1.0, sampled_at, spec))
                .transpose()
                .ok()
                .flatten()
                .flatten()
                .map(|timeline| LiveFade {
                    from: sample.value(),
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
        let progress = live.timeline.bounded_progress(sampled_at) as f32;
        let to = live.to.value();
        self.sample = Some(ViewOpacity::clamped(
            live.from + (to - live.from) * progress,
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

    /// Forgets the observed opacity so the next turn adopts the new one whole
    pub(in crate::shell) fn forget(&mut self) {
        *self = Self::default();
    }

    fn opacity(&self, resolved: ViewOpacity) -> ViewOpacity {
        self.sample.unwrap_or(resolved)
    }
}

impl ShellState {
    /// The focus and drag state one view's configured opacity resolves through
    pub(in crate::shell) fn opacity_state_for(
        &self,
        view_id: ViewId,
        visually_focused: Option<ViewId>,
    ) -> OpacityState {
        OpacityState::new(
            visually_focused == Some(view_id),
            self.desktop.dragged_view() == Some(view_id),
        )
    }

    /// The opacity this view's configuration resolves for its current focus
    /// and drag state, before any crossfade
    pub(in crate::shell) fn view_opacity_target(
        &self,
        view: &View,
        visually_focused: Option<ViewId>,
    ) -> ViewOpacity {
        view.appearance_decision()
            .opacity_value(self.opacity_state_for(view.id(), visually_focused))
    }

    /// The opacity this view is drawn with right now
    pub(in crate::shell) fn drawn_opacity(&self, view: &View) -> ViewOpacity {
        view.opacity_fade.opacity(
            view.appearance_decision()
                .opacity_value(OpacityState::FOCUSED),
        )
    }

    /// Advances every live opacity crossfade, once per compositor turn
    pub(crate) fn prepare_opacity_frame(&mut self, sampled_at: Duration) -> bool {
        let visually_focused = self.visually_focused_view();
        let dragged = self.desktop.dragged_view();
        let master_enabled = self.animations.enabled();
        let spec = self.animations.window_opacity();
        let mut live = false;
        for view in &mut self.views {
            let state = OpacityState::new(
                visually_focused == Some(view.id()),
                dragged == Some(view.id()),
            );
            let target = view.appearance_decision().opacity_value(state);
            live |= view
                .opacity_fade
                .prepare(target, sampled_at, master_enabled, spec);
        }
        live
    }

    pub(crate) fn accept_opacity_frame(&self) -> bool {
        self.views.iter().any(|view| view.opacity_fade.is_live())
    }

    pub(crate) fn settle_opacity_fades(&mut self) -> bool {
        self.views
            .iter_mut()
            .fold(false, |settled, view| settled | view.opacity_fade.settle())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::OpacityFade;
    use sweets_config::ViewOpacity;

    fn opacity(value: f64) -> ViewOpacity {
        ViewOpacity::new(value).expect("the test opacity is inside the validated range")
    }

    fn spec(milliseconds: u16) -> sweets_config::AnimationSpec {
        let source = format!(
            "sweets.animations({{ enabled = true, window_opacity = {{ duration = {milliseconds} }} }})"
        );
        sweets_config::load_source(std::path::Path::new("/test/opacity.lua"), source.as_bytes())
            .expect("the test animation configuration must load")
            .animations()
            .window_opacity()
    }

    /// A window must show its focus state from the first frame it is drawn
    #[test]
    fn the_first_observation_takes_its_opacity_whole() {
        let mut fade = OpacityFade::default();
        assert!(!fade.prepare(opacity(0.8), Duration::ZERO, true, spec(160)));
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(opacity(0.8)));
    }

    #[test]
    fn a_changed_target_crossfades_and_then_stops() {
        let mut fade = OpacityFade::default();
        fade.prepare(ViewOpacity::OPAQUE, Duration::ZERO, true, spec(160));

        assert!(fade.prepare(opacity(0.5), Duration::ZERO, true, spec(160)));
        assert!(fade.is_live());
        let midpoint = fade
            .prepare(opacity(0.5), Duration::from_millis(80), true, spec(160))
            .then(|| fade.sample.expect("a live fade has a sample"))
            .expect("the fade is still running at its midpoint")
            .value();
        assert!(midpoint > 0.5 && midpoint < 1.0, "{midpoint}");

        assert!(!fade.prepare(opacity(0.5), Duration::from_millis(160), true, spec(160)));
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(opacity(0.5)));
    }

    #[test]
    fn a_reversal_resumes_from_the_drawn_opacity() {
        let mut fade = OpacityFade::default();
        fade.prepare(ViewOpacity::OPAQUE, Duration::ZERO, true, spec(160));
        fade.prepare(opacity(0.5), Duration::ZERO, true, spec(160));
        fade.prepare(opacity(0.5), Duration::from_millis(80), true, spec(160));
        let reversed_from = fade.sample.expect("a live fade has a sample");

        assert!(fade.prepare(
            ViewOpacity::OPAQUE,
            Duration::from_millis(80),
            true,
            spec(160)
        ));
        assert_eq!(fade.sample, Some(reversed_from));
        assert!(!fade.prepare(
            ViewOpacity::OPAQUE,
            Duration::from_millis(240),
            true,
            spec(160)
        ));
        assert_eq!(fade.sample, Some(ViewOpacity::OPAQUE));
    }

    #[test]
    fn a_disabled_family_changes_opacity_without_a_fade() {
        for (master, milliseconds) in [(false, 160), (true, 0)] {
            let mut fade = OpacityFade::default();
            fade.prepare(
                ViewOpacity::OPAQUE,
                Duration::ZERO,
                master,
                spec(milliseconds),
            );
            assert!(!fade.prepare(opacity(0.5), Duration::ZERO, master, spec(milliseconds)));
            assert!(!fade.is_live());
            assert_eq!(fade.sample, Some(opacity(0.5)));
        }
    }

    #[test]
    fn settling_reaches_the_target_and_forgetting_drops_the_observation() {
        let mut fade = OpacityFade::default();
        fade.prepare(ViewOpacity::OPAQUE, Duration::ZERO, true, spec(160));
        fade.prepare(opacity(0.5), Duration::ZERO, true, spec(160));
        assert!(fade.settle());
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(opacity(0.5)));
        assert!(!fade.settle());

        fade.forget();
        assert_eq!(fade.sample, None);
        assert!(!fade.prepare(
            ViewOpacity::OPAQUE,
            Duration::from_millis(300),
            true,
            spec(160)
        ));
        assert_eq!(fade.sample, Some(ViewOpacity::OPAQUE));
    }
}
