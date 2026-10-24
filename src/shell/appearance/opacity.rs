use std::time::Duration;

use sweets_config::{DimState, OpacityState, ViewDim, ViewOpacity};

use crate::{animation::Timeline, desktop::ViewId};

use crate::shell::{ShellState, View};

/// one dim colour after the configured straight colour has crossed into the
/// renderer's premultiplied space
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::shell) struct DrawnDim([f32; 4]);

impl DrawnDim {
    pub(in crate::shell) const NONE: Self = Self([0.0; 4]);

    pub(in crate::shell) fn from_config(dim: ViewDim) -> Self {
        let channels = dim.color().map_or_else(
            || [0.0, 0.0, 0.0, dim.alpha()],
            super::border::premultiplied,
        );
        Self(channels)
    }

    fn interpolate(self, to: Self, progress: f32) -> Self {
        let progress = progress.clamp(0.0, 1.0);
        Self(std::array::from_fn(|index| {
            self.0[index] + (to.0[index] - self.0[index]) * progress
        }))
    }

    pub(in crate::shell) const fn channels(self) -> [f32; 4] {
        self.0
    }

    pub(in crate::shell) const fn alpha(self) -> f32 {
        self.0[3]
    }

    pub(in crate::shell) const fn is_none(self) -> bool {
        self.alpha() <= 0.0
    }
}

// DrawnDim is constructed only from finite configured channels and bounded
// interpolation, so its equality is reflexive.
impl Eq for DrawnDim {}

/// what one view is drawn with: its whole-content opacity, the factor a drag
/// attenuates its backdrop effect by, and how far its content is darkened
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) struct DrawnOpacity {
    pub(in crate::shell) content: ViewOpacity,
    pub(in crate::shell) backdrop: ViewOpacity,
    pub(in crate::shell) dim: DrawnDim,
}

impl DrawnOpacity {
    /// one content opacity with no drag attenuating its backdrop and no dim
    pub(in crate::shell) const fn settled(content: ViewOpacity) -> Self {
        Self {
            content,
            backdrop: ViewOpacity::OPAQUE,
            dim: DrawnDim::NONE,
        }
    }

    fn interpolate(from: Self, to: Self, progress: f32) -> Self {
        let axis = |from: ViewOpacity, to: ViewOpacity| {
            ViewOpacity::clamped(from.value() + (to.value() - from.value()) * progress)
        };
        Self {
            content: axis(from.content, to.content),
            backdrop: axis(from.backdrop, to.backdrop),
            dim: from.dim.interpolate(to.dim, progress),
        }
    }
}

/// one view's drawn opacity, and the crossfade carrying it to a new one
#[derive(Debug, Default)]
pub(in crate::shell) struct OpacityFade {
    sample: Option<DrawnOpacity>,
    live: Option<LiveFade>,
}

#[derive(Debug)]
struct LiveFade {
    from: DrawnOpacity,
    to: DrawnOpacity,
    timeline: Timeline,
}

impl OpacityFade {
    /// advances to `sampled_at`, starting or retargeting toward `target`
    pub(in crate::shell) fn prepare(
        &mut self,
        target: DrawnOpacity,
        sampled_at: Duration,
        master_enabled: bool,
        spec: sweets_config::AnimationSpec,
    ) -> bool {
        let Some(sample) = self.sample else {
            self.sample = Some(target);
            return false;
        };
        if self.live.as_ref().is_none_or(|live| live.to != target) {
            // retarget from the drawn sample, keeping content and backdrop on one timeline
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
        let progress = live.timeline.bounded_progress(sampled_at) as f32;
        self.sample = Some(DrawnOpacity::interpolate(live.from, live.to, progress));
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

    /// forgets the observed opacity so the next turn adopts the new one whole
    pub(in crate::shell) fn forget(&mut self) {
        *self = Self::default();
    }

    fn opacity(&self, resolved: impl FnOnce() -> DrawnOpacity) -> DrawnOpacity {
        self.sample.unwrap_or_else(resolved)
    }
}

/// the opacity pair and dim one view resolves in a given state
fn drawn_target(view: &View, state: OpacityState, dim: ViewDim) -> DrawnOpacity {
    let content = view.resolved_opacity_value(state);
    let settled = view.resolved_opacity_value(OpacityState::new(
        state.focused(),
        false,
        state.fullscreen(),
    ));
    let backdrop = if settled.value() > 0.0 {
        ViewOpacity::clamped(content.value() / settled.value())
    } else {
        ViewOpacity::OPAQUE
    };
    DrawnOpacity {
        content,
        backdrop,
        dim: DrawnDim::from_config(dim),
    }
}

impl View {
    pub(in crate::shell) fn resolved_opacity_value(&self, state: OpacityState) -> ViewOpacity {
        if self.opacity_override {
            ViewOpacity::OPAQUE
        } else {
            self.appearance_decision().opacity_value(state)
        }
    }

    fn opaque_in_every_state(&self) -> bool {
        [
            OpacityState::FOCUSED,
            OpacityState::UNFOCUSED,
            OpacityState::new(true, true, false),
            OpacityState::new(false, true, false),
            OpacityState::new(true, false, true),
            OpacityState::new(false, false, true),
        ]
        .into_iter()
        .all(|state| self.appearance_decision().opacity_value(state) == ViewOpacity::OPAQUE)
    }
}

impl ShellState {
    pub(crate) fn set_gaming_mode(&mut self, enabled: bool) {
        if self.gaming_mode == enabled {
            return;
        }
        self.gaming_mode = enabled;
        let ids = self.views.iter().map(View::id).collect::<Vec<_>>();
        for view in &mut self.views {
            view.opacity_fade.forget();
        }
        for id in ids {
            self.refresh_presented_opacity(id);
        }
    }

    pub(crate) fn toggle_focused_opacity(&mut self) -> bool {
        let Some(id) = self.desktop.focused() else {
            tracing::debug!("toggle opacity: nothing is focused");
            return false;
        };
        let Some(view) = self.views.iter_mut().find(|view| view.id() == id) else {
            tracing::debug!(?id, "toggle opacity: focused view is unavailable");
            return false;
        };
        if !view.opacity_override && view.opaque_in_every_state() {
            tracing::debug!(?id, "toggle opacity: view is already opaque in every state");
            return false;
        }
        view.opacity_override = !view.opacity_override;
        let opaque = view.opacity_override;
        self.refresh_presented_opacity(id);
        tracing::info!(?id, opaque, "toggled window opacity override");
        true
    }

    pub(crate) fn clear_opacity_overrides(&mut self) -> bool {
        let changed = self
            .views
            .iter_mut()
            .filter_map(|view| {
                if !view.opacity_override {
                    return None;
                }
                view.opacity_override = false;
                // A reload adopts its resolved appearance whole, including
                // an override it clears, rather than starting a new fade.
                view.opacity_fade.forget();
                Some(view.id())
            })
            .collect::<Vec<_>>();
        for id in &changed {
            self.refresh_presented_opacity(*id);
        }
        !changed.is_empty()
    }

    fn refresh_presented_opacity(&mut self, id: ViewId) {
        let visually_focused = self.visually_focused_view();
        let Some(view) = self.views.iter().find(|view| view.id() == id) else {
            return;
        };
        let decision = view.appearance_decision();
        let opacity = self.view_opacity_target(view, visually_focused);
        let dim = self.view_dim_target(view, visually_focused);
        self.replace_presented_appearance_decision(id, decision, opacity, dim);
    }

    /// whether the held scene, or the live desktop when settled, covers this view
    pub(in crate::shell) fn visually_fullscreen(&self, view_id: ViewId) -> bool {
        self.presented_cover_state().map_or_else(
            || self.desktop.is_fullscreen(view_id),
            |covers| {
                covers.iter().any(|cover| {
                    cover.view == view_id
                        && cover.kind == crate::shell::transaction::CoverKind::Fullscreen
                })
            },
        )
    }

    pub(in crate::shell) fn opacity_state_for(
        &self,
        view_id: ViewId,
        visually_focused: Option<ViewId>,
    ) -> OpacityState {
        OpacityState::new(
            visually_focused == Some(view_id),
            self.desktop.dragged_view() == Some(view_id),
            self.visually_fullscreen(view_id),
        )
    }

    /// the focus and cover state one view's configured dim resolves through
    pub(in crate::shell) fn dim_state_for(
        &self,
        view_id: ViewId,
        visually_focused: Option<ViewId>,
    ) -> DimState {
        DimState::new(
            visually_focused == Some(view_id),
            self.desktop.is_fullscreen(view_id),
        )
    }

    /// resolved opacity before crossfading, including runtime overrides
    pub(in crate::shell) fn view_opacity_target(
        &self,
        view: &View,
        visually_focused: Option<ViewId>,
    ) -> ViewOpacity {
        self.view_opacity_for(view, self.opacity_state_for(view.id(), visually_focused))
    }

    pub(in crate::shell) fn view_opacity_for(
        &self,
        view: &View,
        state: OpacityState,
    ) -> ViewOpacity {
        if self.gaming_mode {
            ViewOpacity::OPAQUE
        } else {
            view.resolved_opacity_value(state)
        }
    }

    /// the dim this view's configuration resolves for its current focus and
    /// cover state, before any crossfade
    pub(in crate::shell) fn view_dim_target(
        &self,
        view: &View,
        visually_focused: Option<ViewId>,
    ) -> ViewDim {
        self.modal_dim_target(
            view.id(),
            view.appearance_decision()
                .dim_value(self.dim_state_for(view.id(), visually_focused)),
        )
    }

    pub(in crate::shell) fn modal_dim_target(&self, id: ViewId, ordinary: ViewDim) -> ViewDim {
        if self.gaming_mode {
            return ViewDim::NONE;
        }
        let modal = self.window.modal_parent().dim();
        if !modal.is_none() && self.has_mapped_modal_child(id) && modal.alpha() > ordinary.alpha() {
            modal
        } else {
            ordinary
        }
    }

    /// the opacity this view is drawn with right now
    pub(in crate::shell) fn drawn_opacity(&self, view: &View) -> DrawnOpacity {
        if self.gaming_mode {
            return DrawnOpacity::settled(ViewOpacity::OPAQUE);
        }
        view.opacity_fade.opacity(|| {
            let focus = self.visually_focused_view();
            drawn_target(
                view,
                self.opacity_state_for(view.id(), focus),
                self.view_dim_target(view, focus),
            )
        })
    }

    /// advances every live opacity crossfade, once per compositor turn
    pub(crate) fn prepare_opacity_frame(&mut self, sampled_at: Duration) -> bool {
        let visually_focused = self.visually_focused_view();
        let dragged = self.desktop.dragged_view();
        let master_enabled = self.animations.enabled();
        let gaming_mode = self.gaming_mode;
        let spec = self.animations.window_opacity();
        let fullscreen = self
            .views
            .iter()
            .filter(|view| self.desktop.is_fullscreen(view.id()))
            .map(View::id)
            .collect::<std::collections::HashSet<_>>();
        let presented_fullscreen = self
            .views
            .iter()
            .filter(|view| self.visually_fullscreen(view.id()))
            .map(View::id)
            .collect::<std::collections::HashSet<_>>();
        let modal_parents = if self.window.modal_parent().dim().is_none() {
            std::collections::HashSet::new()
        } else {
            self.views
                .iter()
                .filter(|view| self.has_mapped_modal_child(view.id()))
                .map(View::id)
                .collect::<std::collections::HashSet<_>>()
        };
        let modal_dim = self.window.modal_parent().dim();
        let mut live = false;
        for view in &mut self.views {
            let state = OpacityState::new(
                visually_focused == Some(view.id()),
                dragged == Some(view.id()),
                presented_fullscreen.contains(&view.id()),
            );
            let dim_state = DimState::new(
                visually_focused == Some(view.id()),
                fullscreen.contains(&view.id()),
            );
            let mut dim = view.appearance_decision().dim_value(dim_state);
            if modal_parents.contains(&view.id()) && modal_dim.alpha() > dim.alpha() {
                dim = modal_dim;
            }
            let target = if gaming_mode {
                DrawnOpacity::settled(ViewOpacity::OPAQUE)
            } else {
                drawn_target(view, state, dim)
            };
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

    use super::{DrawnDim, DrawnOpacity, OpacityFade};
    use sweets_config::{ViewDim, ViewOpacity};

    fn opacity(value: f64) -> ViewOpacity {
        ViewOpacity::new(value).expect("the test opacity is inside the validated range")
    }

    fn settled(value: f64) -> DrawnOpacity {
        DrawnOpacity::settled(opacity(value))
    }

    /// a drag step: the content at its dragged opacity, and the backdrop at
    /// that step expressed as a fraction of the opacity the view would
    /// otherwise have
    fn dragged(content: f64, backdrop: f64) -> DrawnOpacity {
        DrawnOpacity {
            content: opacity(content),
            backdrop: opacity(backdrop),
            dim: DrawnDim::NONE,
        }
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

    /// a window must show its focus state from the first frame it is drawn
    #[test]
    fn the_first_observation_takes_its_opacity_whole() {
        let mut fade = OpacityFade::default();
        assert!(!fade.prepare(settled(0.8), Duration::ZERO, true, spec(160)));
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(settled(0.8)));
    }

    #[test]
    fn a_changed_target_crossfades_and_then_stops() {
        let mut fade = OpacityFade::default();
        fade.prepare(settled(1.0), Duration::ZERO, true, spec(160));

        assert!(fade.prepare(settled(0.5), Duration::ZERO, true, spec(160)));
        assert!(fade.is_live());
        let midpoint = fade
            .prepare(settled(0.5), Duration::from_millis(80), true, spec(160))
            .then(|| fade.sample.expect("a live fade has a sample"))
            .expect("the fade is still running at its midpoint")
            .content
            .value();
        assert!(midpoint > 0.5 && midpoint < 1.0, "{midpoint}");

        assert!(!fade.prepare(settled(0.5), Duration::from_millis(160), true, spec(160)));
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(settled(0.5)));
    }

    #[test]
    fn the_backdrop_follows_the_drag_step_and_not_the_focus_step() {
        let mut fade = OpacityFade::default();
        fade.prepare(settled(1.0), Duration::ZERO, true, spec(160));
        // the first call with a new target starts the timeline; the second
        // samples it part-way
        fade.prepare(settled(0.5), Duration::ZERO, true, spec(160));
        fade.prepare(settled(0.5), Duration::from_millis(80), true, spec(160));
        let focus_step = fade.sample.expect("a live fade has a sample");
        assert!(focus_step.content.value() < 1.0);
        assert_eq!(focus_step.backdrop, ViewOpacity::OPAQUE);

        let mut fade = OpacityFade::default();
        fade.prepare(settled(1.0), Duration::ZERO, true, spec(160));
        assert!(fade.prepare(dragged(0.6, 0.6), Duration::ZERO, true, spec(160)));
        let drag_step = fade
            .prepare(
                dragged(0.6, 0.6),
                Duration::from_millis(80),
                true,
                spec(160),
            )
            .then(|| fade.sample.expect("a live fade has a sample"))
            .expect("the drag fade is still running at its midpoint");
        assert!(drag_step.backdrop.value() > 0.6 && drag_step.backdrop.value() < 1.0);

        assert!(!fade.prepare(
            dragged(0.6, 0.6),
            Duration::from_millis(160),
            true,
            spec(160)
        ));
        assert_eq!(fade.sample, Some(dragged(0.6, 0.6)));
    }

    #[test]
    fn the_dim_rides_the_same_timeline_as_the_content_opacity() {
        let unfocused = DrawnOpacity {
            content: opacity(0.7),
            backdrop: ViewOpacity::OPAQUE,
            dim: DrawnDim::from_config(
                ViewDim::new(0.4).expect("the test dim is inside the validated range"),
            ),
        };
        let mut fade = OpacityFade::default();
        fade.prepare(settled(1.0), Duration::ZERO, true, spec(160));
        assert!(fade.prepare(unfocused, Duration::ZERO, true, spec(160)));

        let midpoint = fade
            .prepare(unfocused, Duration::from_millis(80), true, spec(160))
            .then(|| fade.sample.expect("a live fade has a sample"))
            .expect("the fade is still running at its midpoint");
        assert!(midpoint.content.value() > 0.7 && midpoint.content.value() < 1.0);
        assert!(
            midpoint.dim.alpha() > 0.0 && midpoint.dim.alpha() < 0.4,
            "{midpoint:?}"
        );

        assert!(!fade.prepare(unfocused, Duration::from_millis(160), true, spec(160)));
        assert_eq!(fade.sample, Some(unfocused));
    }

    #[test]
    fn a_coloured_dim_is_premultiplied_before_it_is_blended() {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/dim.lua"),
            br##"sweets.window({ dim_inactive = "#80402080" })"##,
        )
        .expect("the test dim configuration must load");
        let target = DrawnDim::from_config(config.window().dim_inactive());
        let [red, green, blue, alpha] = target.channels();

        assert!((red - 128.0 / 255.0 * alpha).abs() < f32::EPSILON);
        assert!((green - 64.0 / 255.0 * alpha).abs() < f32::EPSILON);
        assert!((blue - 32.0 / 255.0 * alpha).abs() < f32::EPSILON);
        assert!((alpha - 128.0 / 255.0).abs() < f32::EPSILON);

        let halfway = DrawnDim::NONE.interpolate(target, 0.5).channels();
        assert_eq!(halfway, target.channels().map(|channel| channel * 0.5));
    }

    #[test]
    fn a_reversal_resumes_from_the_drawn_opacity() {
        let mut fade = OpacityFade::default();
        fade.prepare(settled(1.0), Duration::ZERO, true, spec(160));
        fade.prepare(settled(0.5), Duration::ZERO, true, spec(160));
        fade.prepare(settled(0.5), Duration::from_millis(80), true, spec(160));
        let reversed_from = fade.sample.expect("a live fade has a sample");

        assert!(fade.prepare(settled(1.0), Duration::from_millis(80), true, spec(160)));
        assert_eq!(fade.sample, Some(reversed_from));
        assert!(!fade.prepare(settled(1.0), Duration::from_millis(240), true, spec(160)));
        assert_eq!(fade.sample, Some(settled(1.0)));
    }

    #[test]
    fn a_disabled_family_changes_opacity_without_a_fade() {
        for (master, milliseconds) in [(false, 160), (true, 0)] {
            let mut fade = OpacityFade::default();
            fade.prepare(settled(1.0), Duration::ZERO, master, spec(milliseconds));
            assert!(!fade.prepare(
                dragged(0.5, 0.5),
                Duration::ZERO,
                master,
                spec(milliseconds)
            ));
            assert!(!fade.is_live());
            assert_eq!(fade.sample, Some(dragged(0.5, 0.5)));
        }
    }

    #[test]
    fn settling_reaches_the_target_and_forgetting_drops_the_observation() {
        let mut fade = OpacityFade::default();
        fade.prepare(settled(1.0), Duration::ZERO, true, spec(160));
        fade.prepare(settled(0.5), Duration::ZERO, true, spec(160));
        assert!(fade.settle());
        assert!(!fade.is_live());
        assert_eq!(fade.sample, Some(settled(0.5)));
        assert!(!fade.settle());

        fade.forget();
        assert_eq!(fade.sample, None);
        assert!(!fade.prepare(settled(1.0), Duration::from_millis(300), true, spec(160)));
        assert_eq!(fade.sample, Some(settled(1.0)));
    }
}
