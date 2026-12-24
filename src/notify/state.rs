use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::{Logical, Point, Size, Transform},
};

use super::{ConfigErrorBarContent, worker};
use crate::shell::{SceneElement, SceneMemory, SceneOverlay};

pub(crate) struct ConfigErrorBars {
    revision: u64,
    content: Option<ConfigErrorBarContent>,
    style: sweets_config::NotifyConfig,
    dismissed: bool,
    render_needed: bool,
    outputs: Vec<worker::OutputSpec>,
    bars: Vec<Bar>,
}

struct Bar {
    output_name: String,
    location: Point<i32, Logical>,
    logical_height: i32,
    size: smithay::utils::Size<i32, Logical>,
    buffer: MemoryRenderBuffer,
}

impl ConfigErrorBars {
    pub(crate) fn new(style: sweets_config::NotifyConfig) -> Self {
        Self {
            revision: 0,
            content: None,
            style,
            dismissed: false,
            render_needed: false,
            outputs: Vec::new(),
            bars: Vec::new(),
        }
    }

    pub(crate) fn show(
        &mut self,
        content: ConfigErrorBarContent,
        style: &sweets_config::NotifyConfig,
    ) -> bool {
        self.revision = next_revision(self.revision);
        self.content = Some(content);
        if self.style.position() != style.position() {
            self.bars.clear();
        }
        self.style = style.clone();
        self.dismissed = false;
        self.render_needed = true;
        true
    }

    /// keeps an unresolved error up after an accepted reload, unless it was dismissed
    pub(crate) fn keep(
        &mut self,
        content: ConfigErrorBarContent,
        style: &sweets_config::NotifyConfig,
    ) -> bool {
        if self.dismissed && self.content.as_ref() == Some(&content) {
            return false;
        }
        self.show(content, style)
    }

    pub(crate) fn clear(&mut self) -> bool {
        let changed = self.content.take().is_some() || !self.bars.is_empty();
        self.revision = next_revision(self.revision);
        self.dismissed = false;
        self.render_needed = false;
        self.bars.clear();
        changed
    }

    pub(crate) fn dismiss(&mut self) -> bool {
        if self.content.is_none() || self.dismissed {
            return false;
        }
        self.revision = next_revision(self.revision);
        self.dismissed = true;
        self.render_needed = false;
        self.bars.clear();
        true
    }

    pub(crate) fn set_outputs(&mut self, outputs: Vec<worker::OutputSpec>) {
        if self.outputs == outputs {
            return;
        }
        self.outputs = outputs;
        if self.is_open() {
            // Hold the painted reservation until a replacement is ready.
            self.revision = next_revision(self.revision);
            self.render_needed = true;
        }
    }

    pub(crate) fn outputs_changed(&mut self) {
        if self.is_open() {
            self.revision = next_revision(self.revision);
            self.render_needed = true;
            self.bars.clear();
        }
    }

    pub(crate) fn take_render_request(&mut self) -> Option<worker::ConfigErrorBarRequest> {
        if !self.render_needed || self.dismissed {
            return None;
        }
        let content = self.content.clone()?;
        self.render_needed = false;
        Some(worker::ConfigErrorBarRequest {
            revision: self.revision,
            content,
            style: self.style.clone(),
            outputs: self.outputs.clone(),
        })
    }

    pub(crate) fn retry_render(&mut self) {
        if self.content.is_some() && !self.dismissed {
            self.render_needed = true;
        }
    }

    pub(crate) fn apply(&mut self, result: worker::ConfigErrorBarResult) -> bool {
        if result.revision != self.revision || self.content.is_none() || self.dismissed {
            self.retry_render();
            return false;
        }
        apply_output_rasters(
            &mut self.bars,
            result.bars,
            |bar| &bar.output_name,
            |bar| Bar {
                output_name: bar.output_name,
                location: bar.location,
                logical_height: crate::notify::render::logical_extent(
                    bar.pixel_size.h,
                    bar.buffer_scale,
                ),
                size: bar
                    .pixel_size
                    .to_logical(bar.buffer_scale, Transform::Normal),
                buffer: MemoryRenderBuffer::from_slice(
                    &bar.pixels,
                    Fourcc::Argb8888,
                    bar.pixel_size,
                    bar.buffer_scale,
                    Transform::Normal,
                    None,
                ),
            },
        )
    }

    /// logical space occupied at each output edge by the currently painted bar
    pub(crate) fn insets_on(&self, output_name: &str, top: i32, bottom: i32) -> (i32, i32) {
        let Some(bar) = self.bars.iter().find(|bar| bar.output_name == output_name) else {
            return (0, 0);
        };
        match self.style.position() {
            sweets_config::NotifyPosition::Top => (
                bar.location
                    .y
                    .saturating_add(bar.logical_height)
                    .saturating_sub(top),
                0,
            ),
            sweets_config::NotifyPosition::Bottom => (0, bottom.saturating_sub(bar.location.y)),
        }
    }

    pub(crate) fn contains_point(&self, point: Point<f64, Logical>) -> bool {
        !self.dismissed
            && self.content.is_some()
            && self.bars.iter().any(|bar| {
                smithay::utils::Rectangle::new(bar.location, bar.size)
                    .to_f64()
                    .contains(point)
            })
    }

    pub(crate) fn scene_elements(&self) -> Vec<SceneElement> {
        if !self.is_open() {
            return Vec::new();
        }
        self.bars
            .iter()
            .map(|bar| {
                SceneElement::Memory(SceneMemory {
                    overlay: SceneOverlay::ConfigError,
                    buffer: bar.buffer.clone(),
                    location: bar.location,
                    output_name: bar.output_name.clone(),
                    alpha: 1.0,
                })
            })
            .collect()
    }

    pub(crate) fn is_open(&self) -> bool {
        self.content.is_some() && !self.dismissed
    }
}

/// keeps the last raster on failed outputs and retires outputs absent from the result
pub(super) fn apply_output_rasters<T>(
    live: &mut Vec<T>,
    results: Vec<worker::OutputRaster>,
    output_name: impl Fn(&T) -> &str,
    install: impl Fn(worker::RenderedOverlay) -> T,
) -> bool {
    let mut previous = std::mem::take(live);
    let mut changed = false;
    for result in results {
        match result {
            worker::OutputRaster::Rendered(raster) => {
                live.push(install(raster));
                changed = true;
            }
            worker::OutputRaster::Failed(name) => {
                if let Some(index) = previous.iter().position(|old| output_name(old) == name) {
                    live.push(previous.swap_remove(index));
                }
            }
        }
    }
    changed || !previous.is_empty()
}

fn next_revision(revision: u64) -> u64 {
    revision.wrapping_add(1).max(1)
}

pub(crate) fn output_spec(
    name: String,
    location: Point<i32, Logical>,
    size: Size<i32, Logical>,
    scale: f64,
) -> worker::OutputSpec {
    worker::OutputSpec {
        name,
        location,
        size,
        scale,
    }
}

#[cfg(test)]
mod tests {
    use super::ConfigErrorBars;
    use crate::notify::{ConfigErrorBarContent, worker::ConfigErrorBarResult};

    #[test]
    fn dismissal_and_stale_results_cannot_resurrect_an_error_bar() {
        let style = sweets_config::NotifyConfig::default();
        let mut bars = ConfigErrorBars::new(style.clone());
        assert!(bars.show(
            ConfigErrorBarContent::apply_error(std::path::Path::new("sweets.lua"), "first"),
            &style
        ));
        let first = bars
            .take_render_request()
            .expect("shown error should request rendering");

        assert!(bars.dismiss());
        assert!(!bars.apply(ConfigErrorBarResult {
            revision: first.revision,
            bars: Vec::new(),
        }));
        assert!(bars.take_render_request().is_none());

        assert!(bars.show(
            ConfigErrorBarContent::apply_error(std::path::Path::new("sweets.lua"), "second"),
            &style
        ));
        let second = bars
            .take_render_request()
            .expect("new failure should render after dismissal");
        assert!(second.revision > first.revision);

        // an accepted reload repeats an unresolved error, but not one already dismissed
        let shader =
            ConfigErrorBarContent::apply_error(std::path::Path::new("open.glsl"), "shader");
        assert!(bars.keep(shader.clone(), &style));
        assert!(bars.dismiss());
        assert!(!bars.keep(shader, &style));
        assert!(bars.take_render_request().is_none());
        assert!(bars.clear());
        assert!(bars.take_render_request().is_none());
    }
}
