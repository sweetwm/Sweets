use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::{Logical, Point, Transform},
};

use super::{bounded_text, state::apply_output_rasters, worker};
use crate::shell::{SceneElement, SceneMemory, SceneOverlay};

/// bound on the displayed name. The configuration boundary already caps a mode
/// name far below this, so the bound only has to be safe rather than tight
const NAME_BYTES: usize = 64;
const NOTICE_BYTES: usize = 256;
const ELLIPSIS: &str = "…";

/// bounded text the indicator draws for one active mode
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ModeIndicatorContent {
    pub(super) name: String,
}

impl ModeIndicatorContent {
    pub(crate) fn new(name: &str) -> Self {
        Self {
            name: bounded_text(name, NAME_BYTES, ELLIPSIS),
        }
    }

    fn notice(text: &str) -> Self {
        Self {
            name: bounded_text(text, NOTICE_BYTES, ELLIPSIS),
        }
    }
}

/// compositor-owned overlay naming the active binding mode on every enabled
/// output. It follows the config-error bar's contract: bounded text, off-loop
/// rasterization, invalidation on output topology change, and exclusion from
/// the secure session-lock scene
pub(crate) struct ModeIndicator {
    revision: u64,
    content: Option<ModeIndicatorContent>,
    style: sweets_config::ModeIndicatorConfig,
    render_needed: bool,
    indicators: Vec<Indicator>,
    overlay: SceneOverlay,
    respect_enabled: bool,
}

struct Indicator {
    output_name: String,
    location: Point<i32, Logical>,
    size: smithay::utils::Size<i32, Logical>,
    buffer: MemoryRenderBuffer,
}

impl ModeIndicator {
    pub(crate) fn new(style: sweets_config::ModeIndicatorConfig) -> Self {
        Self {
            revision: 0,
            content: None,
            style,
            render_needed: false,
            indicators: Vec::new(),
            overlay: SceneOverlay::ModeIndicator,
            respect_enabled: true,
        }
    }

    pub(crate) fn quit_notice(style: sweets_config::ModeIndicatorConfig) -> Self {
        Self {
            overlay: SceneOverlay::QuitNotice,
            respect_enabled: false,
            ..Self::new(style)
        }
    }

    pub(crate) fn lock_notice() -> Self {
        Self {
            overlay: SceneOverlay::LockNotice,
            respect_enabled: false,
            ..Self::new(sweets_config::ModeIndicatorConfig::default())
        }
    }

    /// announces one mode, or clears the overlay for the default set. Returns
    /// whether the display changed and therefore owes a redraw
    pub(crate) fn show(&mut self, mode: Option<&str>) -> bool {
        let content = mode
            .filter(|_| !self.respect_enabled || self.style.enabled())
            .map(|text| {
                if matches!(
                    self.overlay,
                    SceneOverlay::QuitNotice | SceneOverlay::LockNotice
                ) {
                    ModeIndicatorContent::notice(text)
                } else {
                    ModeIndicatorContent::new(text)
                }
            });
        if content == self.content {
            return false;
        }
        self.revision = next_revision(self.revision);
        self.render_needed = content.is_some();
        let had_pixels = !self.indicators.is_empty();
        if content.is_none() {
            self.indicators.clear();
        }
        self.content = content;
        self.render_needed || had_pixels
    }

    /// applies a reload. A restyle re-rasterizes a live indicator, and turning
    /// the indicator off retires it without leaving the mode
    pub(crate) fn replace_style(&mut self, style: &sweets_config::ModeIndicatorConfig) -> bool {
        if &self.style == style {
            return false;
        }
        self.style = style.clone();
        if self.content.is_none() {
            return false;
        }
        if self.respect_enabled && !self.style.enabled() {
            self.content = None;
            self.revision = next_revision(self.revision);
            self.render_needed = false;
            let had_pixels = !self.indicators.is_empty();
            self.indicators.clear();
            return had_pixels;
        }
        self.invalidate();
        true
    }

    /// output topology, scale, or config-error bar height changed under a live
    /// indicator, so its per-output buffers no longer describe the screen
    pub(crate) fn outputs_changed(&mut self) {
        if self.content.is_some() {
            self.invalidate();
            self.indicators.clear();
        }
    }

    pub(crate) fn bar_changed(&mut self) {
        if self.content.is_some() {
            self.invalidate();
        }
    }

    fn invalidate(&mut self) {
        self.revision = next_revision(self.revision);
        self.render_needed = true;
    }

    pub(crate) fn take_render_request(
        &mut self,
        outputs: Vec<worker::IndicatorOutputSpec>,
    ) -> Option<worker::ModeIndicatorRequest> {
        if !self.render_needed {
            return None;
        }
        let content = self.content.clone()?;
        self.render_needed = false;
        Some(worker::ModeIndicatorRequest {
            revision: self.revision,
            content,
            style: self.style.clone(),
            outputs,
        })
    }

    pub(crate) fn wants_render(&self) -> bool {
        self.render_needed && self.content.is_some()
    }

    pub(crate) fn retry_render(&mut self) {
        if self.content.is_some() {
            self.render_needed = true;
        }
    }

    pub(crate) fn apply(&mut self, result: worker::ModeIndicatorResult) -> bool {
        if result.revision != self.revision || self.content.is_none() {
            self.retry_render();
            return false;
        }
        apply_output_rasters(
            &mut self.indicators,
            result.indicators,
            |indicator| &indicator.output_name,
            |indicator| Indicator {
                output_name: indicator.output_name,
                location: indicator.location,
                size: indicator
                    .pixel_size
                    .to_logical(indicator.buffer_scale, Transform::Normal),
                buffer: MemoryRenderBuffer::from_slice(
                    &indicator.pixels,
                    Fourcc::Argb8888,
                    indicator.pixel_size,
                    indicator.buffer_scale,
                    Transform::Normal,
                    None,
                ),
            },
        )
    }

    pub(crate) fn contains_point(&self, point: Point<f64, Logical>) -> bool {
        self.content.is_some()
            && self.indicators.iter().any(|indicator| {
                smithay::utils::Rectangle::new(indicator.location, indicator.size)
                    .to_f64()
                    .contains(point)
            })
    }

    pub(crate) fn scene_elements(&self) -> Vec<SceneElement> {
        if self.content.is_none() {
            return Vec::new();
        }
        self.indicators
            .iter()
            .map(|indicator| {
                SceneElement::Memory(SceneMemory {
                    overlay: self.overlay,
                    buffer: indicator.buffer.clone(),
                    location: indicator.location,
                    output_name: indicator.output_name.clone(),
                    alpha: 1.0,
                })
            })
            .collect()
    }

    pub(crate) fn is_open(&self) -> bool {
        self.content.is_some()
    }
}

fn next_revision(revision: u64) -> u64 {
    revision.wrapping_add(1).max(1)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{ModeIndicator, ModeIndicatorContent};
    use crate::notify::worker::{ModeIndicatorResult, OutputRaster};

    fn style(source: &str) -> sweets_config::ModeIndicatorConfig {
        sweets_config::load_source(Path::new("/test/sweets.lua"), source.as_bytes())
            .expect("test indicator configuration should load")
            .mode_indicator()
            .clone()
    }

    #[test]
    fn a_stale_result_cannot_resurrect_a_retired_indicator() {
        let mut indicator = ModeIndicator::new(sweets_config::ModeIndicatorConfig::default());
        assert!(indicator.show(Some("resize")));
        let first = indicator
            .take_render_request(Vec::new())
            .expect("an active mode should request rendering");
        assert!(indicator.apply(ModeIndicatorResult {
            revision: first.revision,
            indicators: vec![OutputRaster::Rendered(overlay())],
        }));

        // leaving the mode retires the overlay and owes a redraw, and the
        // render it had already queued must not paint it back
        assert!(indicator.show(None));
        assert!(indicator.scene_elements().is_empty());
        assert!(!indicator.apply(ModeIndicatorResult {
            revision: first.revision,
            indicators: vec![OutputRaster::Rendered(overlay())],
        }));
        assert!(indicator.take_render_request(Vec::new()).is_none());
        assert!(indicator.scene_elements().is_empty());
    }

    /// one pixel of a rendered indicator, so a test can distinguish an overlay
    /// that is on screen from one that has only been requested
    fn overlay() -> super::worker::RenderedOverlay {
        super::worker::RenderedOverlay {
            output_name: "HL-1".to_owned(),
            location: (0, 0).into(),
            pixel_size: (2, 2).into(),
            buffer_scale: 1,
            pixels: vec![0; 16],
        }
    }

    #[test]
    fn a_failed_output_keeps_its_raster_and_an_omitted_output_retires() {
        let mut indicator = ModeIndicator::new(sweets_config::ModeIndicatorConfig::default());
        indicator.show(Some("resize"));
        let result = |revision, indicators| ModeIndicatorResult {
            revision,
            indicators,
        };
        let peer = |x| {
            let mut raster = overlay();
            raster.output_name = "HL-2".to_owned();
            raster.location.x = x;
            OutputRaster::Rendered(raster)
        };
        assert!(indicator.apply(result(
            indicator.revision,
            vec![OutputRaster::Rendered(overlay()), peer(10)],
        )));
        indicator.bar_changed();
        assert!(indicator.apply(result(
            indicator.revision,
            vec![OutputRaster::Failed("HL-1".to_owned()), peer(20)],
        )));
        assert_eq!(indicator.indicators.len(), 2);
        assert!(indicator.contains_point((0.5, 0.5).into()));
        assert!(indicator.contains_point((20.5, 0.5).into()));
        assert!(!indicator.contains_point((10.5, 0.5).into()));

        indicator.bar_changed();
        assert!(indicator.apply(result(
            indicator.revision,
            vec![OutputRaster::Failed("HL-2".to_owned())],
        )));
        assert!(!indicator.contains_point((0.5, 0.5).into()));
        assert!(indicator.contains_point((20.5, 0.5).into()));
    }

    #[test]
    fn a_disabled_indicator_announces_nothing_and_re_renders_on_restyle() {
        let disabled = style("sweets.mode_indicator({ enabled = false })");
        let mut indicator = ModeIndicator::new(disabled);
        assert!(!indicator.show(Some("resize")));
        assert!(indicator.take_render_request(Vec::new()).is_none());

        // enabling it during a reload must announce the mode already running.
        let enabled = sweets_config::ModeIndicatorConfig::default();
        assert!(!indicator.replace_style(&enabled));
        assert!(indicator.show(Some("resize")));
        let first = indicator
            .take_render_request(Vec::new())
            .expect("an enabled indicator should request rendering");

        let restyled = style("sweets.mode_indicator({ margin = 48 })");
        assert!(indicator.replace_style(&restyled));
        let second = indicator
            .take_render_request(Vec::new())
            .expect("a restyle should re-rasterize a live indicator");
        assert!(second.revision > first.revision);
        assert_eq!(second.content, ModeIndicatorContent::new("resize"));
    }

    #[test]
    fn a_topology_change_invalidates_a_live_indicator_only() {
        let mut indicator = ModeIndicator::new(sweets_config::ModeIndicatorConfig::default());
        indicator.outputs_changed();
        assert!(indicator.take_render_request(Vec::new()).is_none());

        assert!(indicator.show(Some("resize")));
        let first = indicator
            .take_render_request(Vec::new())
            .expect("an active mode should request rendering");
        assert!(indicator.apply(ModeIndicatorResult {
            revision: first.revision,
            indicators: vec![OutputRaster::Rendered(overlay())],
        }));
        assert_eq!(indicator.scene_elements().len(), 1);

        indicator.outputs_changed();
        assert!(indicator.scene_elements().is_empty());
        assert!(indicator.take_render_request(Vec::new()).is_some());
    }
}
