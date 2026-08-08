use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::{Logical, Point, Size, Transform},
};

use super::{bounded_message, worker};
use crate::shell::{SceneElement, SceneMemory};

pub(crate) struct ConfigErrorBars {
    revision: u64,
    message: Option<String>,
    style: sweets_config::NotifyConfig,
    dismissed: bool,
    render_needed: bool,
    bars: Vec<Bar>,
}

struct Bar {
    output_name: String,
    location: Point<i32, Logical>,
    buffer: MemoryRenderBuffer,
}

impl ConfigErrorBars {
    pub(crate) fn new(style: sweets_config::NotifyConfig) -> Self {
        Self {
            revision: 0,
            message: None,
            style,
            dismissed: false,
            render_needed: false,
            bars: Vec::new(),
        }
    }

    pub(crate) fn show(&mut self, message: &str, style: &sweets_config::NotifyConfig) -> bool {
        self.revision = next_revision(self.revision);
        self.message = Some(bounded_message(message));
        self.style = style.clone();
        self.dismissed = false;
        self.render_needed = true;
        self.bars.clear();
        true
    }

    pub(crate) fn clear(&mut self) -> bool {
        let changed = self.message.take().is_some() || !self.bars.is_empty();
        self.revision = next_revision(self.revision);
        self.dismissed = false;
        self.render_needed = false;
        self.bars.clear();
        changed
    }

    pub(crate) fn dismiss(&mut self) -> bool {
        if self.message.is_none() || self.dismissed {
            return false;
        }
        self.revision = next_revision(self.revision);
        self.dismissed = true;
        self.render_needed = false;
        self.bars.clear();
        true
    }

    pub(crate) fn outputs_changed(&mut self) {
        if self.message.is_some() && !self.dismissed {
            self.revision = next_revision(self.revision);
            self.render_needed = true;
            self.bars.clear();
        }
    }

    pub(crate) fn take_render_request(
        &mut self,
        outputs: Vec<worker::OutputSpec>,
    ) -> Option<worker::ConfigErrorBarRequest> {
        if !self.render_needed || self.dismissed {
            return None;
        }
        let message = self.message.clone()?;
        self.render_needed = false;
        Some(worker::ConfigErrorBarRequest {
            revision: self.revision,
            message,
            style: self.style.clone(),
            outputs,
        })
    }

    pub(crate) fn retry_render(&mut self) {
        if self.message.is_some() && !self.dismissed {
            self.render_needed = true;
        }
    }

    pub(crate) fn apply(&mut self, result: worker::ConfigErrorBarResult) -> bool {
        if result.revision != self.revision || self.message.is_none() || self.dismissed {
            self.retry_render();
            return false;
        }
        self.bars = result
            .bars
            .into_iter()
            .map(|bar| Bar {
                output_name: bar.output_name,
                location: bar.location,
                buffer: MemoryRenderBuffer::from_slice(
                    &bar.pixels,
                    Fourcc::Argb8888,
                    bar.pixel_size,
                    bar.buffer_scale,
                    Transform::Normal,
                    None,
                ),
            })
            .collect();
        !self.bars.is_empty()
    }

    pub(crate) fn scene_elements(&self) -> Vec<SceneElement> {
        if self.dismissed || self.message.is_none() {
            return Vec::new();
        }
        self.bars
            .iter()
            .map(|bar| {
                SceneElement::Memory(SceneMemory {
                    buffer: bar.buffer.clone(),
                    location: bar.location,
                    output_name: bar.output_name.clone(),
                })
            })
            .collect()
    }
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
    use crate::notify::worker::ConfigErrorBarResult;

    #[test]
    fn dismissal_and_stale_results_cannot_resurrect_an_error_bar() {
        let style = sweets_config::NotifyConfig::default();
        let mut bars = ConfigErrorBars::new(style.clone());
        assert!(bars.show("first", &style));
        let first = bars
            .take_render_request(Vec::new())
            .expect("shown error should request rendering");

        assert!(bars.dismiss());
        assert!(!bars.apply(ConfigErrorBarResult {
            revision: first.revision,
            bars: Vec::new(),
        }));
        assert!(bars.take_render_request(Vec::new()).is_none());

        assert!(bars.show("second", &style));
        let second = bars
            .take_render_request(Vec::new())
            .expect("new failure should render after dismissal");
        assert!(second.revision > first.revision);
        assert!(bars.clear());
        assert!(bars.take_render_request(Vec::new()).is_none());
    }
}
