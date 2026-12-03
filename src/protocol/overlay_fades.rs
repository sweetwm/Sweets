use std::time::Duration;

use sweets_config::AnimationSpec;

use super::State;
use crate::{animation::Timeline, shell::SceneElement};

#[derive(Default)]
pub(super) struct OverlayFades {
    overlays: [OverlayFade; 5],
    bar_insets: Vec<(String, (i32, i32))>,
}

#[derive(Default)]
struct OverlayFade {
    rasters: Vec<SceneElement>,
    timeline: Option<Timeline>,
    shown: bool,
    alpha: f64,
}

impl OverlayFade {
    fn update(
        &mut self,
        now: Duration,
        spec: AnimationSpec,
        live: Vec<SceneElement>,
        open: bool,
        output: Option<&str>,
    ) {
        if output.is_some_and(|name| {
            self.rasters
                .iter()
                .any(|raster| raster.output_name() != name)
        }) {
            *self = Self::default();
        }
        if open && live.is_empty() {
            // a reopened panel can keep fading while its replacement is rasterized
            if self.shown {
                *self = Self::default();
            }
        } else {
            let shown = !live.is_empty();
            if shown {
                self.rasters = live;
            }
            if shown != self.shown {
                self.shown = shown;
                self.timeline =
                    match Timeline::from_config(true, self.alpha, f64::from(shown), now, spec) {
                        Ok(timeline) => timeline,
                        Err(error) => {
                            tracing::debug!(%error, "refused overlay fade");
                            None
                        }
                    };
            }
        }

        let endpoint = f64::from(self.shown);
        self.alpha = match self.timeline {
            Some(timeline) if !timeline.is_done(now) => {
                timeline.bounded_value(now).unwrap_or(endpoint)
            }
            _ => {
                self.timeline = None;
                if !self.shown {
                    self.rasters.clear();
                }
                endpoint
            }
        };
    }

    fn elements(&self) -> impl Iterator<Item = SceneElement> + '_ {
        self.rasters.iter().filter_map(|raster| match raster {
            SceneElement::Memory(memory) if self.alpha > 0.0 => {
                let mut memory = memory.clone();
                memory.alpha = self.alpha as f32;
                Some(SceneElement::Memory(memory))
            }
            _ => None,
        })
    }
}

impl State {
    pub(super) fn overlay_animation(&self) -> Option<AnimationSpec> {
        let animations = self.shell.animations();
        let spec = animations.overlay();
        (animations.enabled() && spec.enabled() && !spec.duration().is_zero()).then_some(spec)
    }

    fn overlay_rasters(&self) -> [(Vec<SceneElement>, bool, Option<&str>); 5] {
        [
            (
                self.config_error_bars.scene_elements(),
                self.config_error_bars.is_open(),
                None,
            ),
            (
                self.bindings_overlay.scene_elements(),
                self.bindings_overlay.is_open(),
                self.bindings_overlay.output(),
            ),
            (
                self.mode_indicator.scene_elements(),
                self.mode_indicator.is_open(),
                None,
            ),
            (self.quit.scene_elements(), self.quit.notice_is_open(), None),
            (
                self.switcher_overlay.scene_elements(),
                self.switcher_overlay.output().is_some(),
                self.switcher_overlay.output(),
            ),
        ]
    }

    pub(crate) fn prepare_overlay_frame(&mut self, now: Duration) -> bool {
        let Some(spec) = self
            .overlay_animation()
            .filter(|_| !self.is_session_locked())
        else {
            return false;
        };
        let rasters = self
            .overlay_rasters()
            .map(|(raster, open, output)| (raster, open, output.map(str::to_owned)));
        for (fade, (raster, open, output)) in self.overlay_fades.overlays.iter_mut().zip(rasters) {
            fade.update(now, spec, raster, open, output.as_deref());
        }
        let [bar, ..] = &self.overlay_fades.overlays;
        if bar.shown {
            self.overlay_fades.bar_insets = bar
                .rasters
                .iter()
                .map(|raster| {
                    let output = raster.output_name();
                    (output.to_owned(), self.overlay_bar_insets_on(output))
                })
                .collect();
        }
        if bar.rasters.is_empty() && self.release_overlay_bar_insets() {
            self.sync_layer_work_areas();
            return true;
        }
        false
    }

    pub(super) fn overlay_bar_insets_on(&self, output: &str) -> (i32, i32) {
        if self.config_error_bars.is_open() {
            let insets = self
                .outputs
                .iter()
                .find(|entry| entry.output.name() == output)
                .map_or((0, 0), |entry| {
                    let top = entry.output.current_location().y;
                    self.config_error_bars
                        .insets_on(output, top, top.saturating_add(entry.size.h))
                });
            let [bar, ..] = &self.overlay_fades.overlays;
            if insets != (0, 0) || bar.shown {
                return insets;
            }
        }
        self.overlay_fades
            .bar_insets
            .iter()
            .find(|(name, _)| name == output)
            .map_or((0, 0), |(_, insets)| *insets)
    }

    fn release_overlay_bar_insets(&mut self) -> bool {
        if self.overlay_fades.bar_insets.is_empty() {
            return false;
        }
        self.overlay_fades.bar_insets.clear();
        self.overlay_bar_placement_changed();
        true
    }

    pub(crate) fn overlay_fade_paces_output(&self, output: &str) -> bool {
        self.overlay_fades.overlays.iter().any(|fade| {
            fade.timeline.is_some()
                && fade
                    .rasters
                    .iter()
                    .any(|raster| raster.output_name() == output)
        })
    }

    pub(super) fn overlay_scene_elements(&self) -> Vec<SceneElement> {
        if self.overlay_animation().is_some() {
            self.overlay_fades
                .overlays
                .iter()
                .flat_map(OverlayFade::elements)
                .collect()
        } else {
            self.overlay_rasters()
                .into_iter()
                .flat_map(|(rasters, _, _)| rasters)
                .collect()
        }
    }

    pub(super) fn replace_overlay_animation(&mut self, previous: Option<AnimationSpec>) -> bool {
        previous != self.overlay_animation() && self.settle_overlay_fades()
    }

    pub(super) fn settle_overlay_fades(&mut self) -> bool {
        let changed = self
            .overlay_fades
            .overlays
            .iter()
            .any(|fade| fade.timeline.is_some());
        let bar_released = if self.is_session_locked() || self.overlay_animation().is_none() {
            self.discard_overlay_fades()
        } else {
            let visible = self.overlay_rasters().map(|(rasters, _, _)| rasters);
            let bar_released = visible[0].is_empty() && self.release_overlay_bar_insets();
            for (fade, rasters) in self.overlay_fades.overlays.iter_mut().zip(visible) {
                let shown = !rasters.is_empty();
                *fade = OverlayFade {
                    rasters,
                    timeline: None,
                    shown,
                    alpha: f64::from(shown),
                };
            }
            bar_released
        };
        if bar_released {
            self.sync_layer_work_areas();
        }
        changed || bar_released
    }

    pub(super) fn discard_overlay_fades(&mut self) -> bool {
        let bar_released = self.release_overlay_bar_insets();
        self.overlay_fades = OverlayFades::default();
        bar_released
    }
}
