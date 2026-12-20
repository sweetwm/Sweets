use std::sync::Arc;

use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::{Logical, Point, Rectangle, Transform},
};

use super::worker;
use crate::{
    shell::{SceneElement, SceneMemory, SceneOverlay, ViewIconPixels},
    switcher::SwitcherEntry,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SwitcherContent {
    pub(crate) preview: Option<crate::desktop::ViewId>,
    pub(crate) rows: Vec<SwitcherRow>,
    pub(crate) selected: usize,
    pub(crate) theme: Option<String>,
    pub(crate) theme_revision: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SwitcherRow {
    pub(crate) title: String,
    pub(crate) app_id: String,
    pub(crate) icon: Option<SwitcherIcon>,
    pub(crate) lookup: super::IconLookup,
}

/// one square icon, premultiplied R, G, B, A, row-major
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SwitcherIcon {
    pub(crate) edge: i32,
    pub(crate) pixels: Arc<[u8]>,
}

impl SwitcherContent {
    /// builds panel rows with retained pixels and worker lookup identities
    pub(crate) fn new(entries: &[SwitcherEntry], selected: usize, icon_size: i32) -> Self {
        Self {
            preview: None,
            rows: entries
                .iter()
                .map(|entry| SwitcherRow {
                    lookup: super::IconLookup {
                        name: entry
                            .icon()
                            .and_then(|icon| icon.name())
                            .filter(|name| name.len() <= 256)
                            .map(str::to_owned),
                        app_id: entry.app_id().to_owned(),
                    },
                    title: entry.title().to_owned(),
                    app_id: entry.app_id().to_owned(),
                    icon: (icon_size > 0)
                        .then(|| best_icon(entry, icon_size))
                        .flatten(),
                })
                .collect(),
            selected,
            theme: None,
            theme_revision: 0,
        }
    }
}

/// Selects the retained buffer nearest the panel's icon size.
fn best_icon(entry: &SwitcherEntry, wanted: i32) -> Option<SwitcherIcon> {
    entry
        .icon()?
        .buffers()
        .iter()
        .filter_map(|buffer| match buffer.pixels() {
            ViewIconPixels::Retained(pixels) => Some(SwitcherIcon {
                edge: buffer.size(),
                pixels: Arc::clone(pixels),
            }),
            ViewIconPixels::TooLarge | ViewIconPixels::Unsupported => None,
        })
        .filter(|icon| icon.edge > 0)
        .min_by_key(|icon| (icon.edge - wanted).abs())
}

pub(crate) struct SwitcherOverlay {
    revision: u64,
    content: Option<SwitcherContent>,
    style: sweets_config::RecentWindowsConfig,
    output: Option<String>,
    render_needed: bool,
    panel: Option<Panel>,
}

struct Panel {
    preview_background: smithay::backend::renderer::element::Id,
    preview: Option<(crate::desktop::ViewId, Rectangle<i32, Logical>)>,
    output_name: String,
    location: Point<i32, Logical>,
    size: smithay::utils::Size<i32, Logical>,
    buffer: MemoryRenderBuffer,
}

impl SwitcherOverlay {
    pub(crate) fn output(&self) -> Option<&str> {
        self.output.as_deref()
    }

    pub(crate) fn new(style: sweets_config::RecentWindowsConfig) -> Self {
        Self {
            revision: 0,
            content: None,
            style,
            output: None,
            render_needed: false,
            panel: None,
        }
    }

    /// shows the panel on one output, or clears it. Returns whether the display
    /// changed and therefore owes a redraw
    pub(crate) fn show(&mut self, content: Option<(SwitcherContent, String)>) -> bool {
        let (content, output) = match content {
            Some((content, output)) => (Some(content), Some(output)),
            None => (None, None),
        };
        if content == self.content && output == self.output {
            return false;
        }
        self.revision = next_revision(self.revision);
        self.render_needed = content.is_some();
        let retire = content.is_none() || output != self.output;
        let had_pixels = self.panel.is_some();
        if retire {
            self.panel = None;
        }
        self.content = content;
        self.output = output;
        retire && had_pixels
    }

    pub(crate) fn replace_style(&mut self, style: &sweets_config::RecentWindowsConfig) -> bool {
        if &self.style == style {
            return false;
        }
        self.style = style.clone();
        // a reload closes a live switcher, so there is never a panel to restyle
        false
    }

    /// keeps the live pixels until the panel is placed beside the new bar
    pub(crate) fn bar_changed(&mut self) {
        if self.content.is_some() {
            self.revision = next_revision(self.revision);
            self.render_needed = true;
        }
    }

    pub(crate) fn outputs_changed(&mut self) {
        if self.content.is_some() {
            self.revision = next_revision(self.revision);
            self.render_needed = true;
            self.panel = None;
        }
    }

    pub(crate) fn take_render_request(
        &mut self,
        outputs: &[worker::OutputSpec],
    ) -> Option<worker::SwitcherRequest> {
        if !self.render_needed {
            return None;
        }
        let content = self.content.clone()?;
        let name = self.output.clone()?;
        let Some(output) = outputs.iter().find(|output| output.name == name) else {
            self.render_needed = false;
            self.panel = None;
            return None;
        };
        self.render_needed = false;
        Some(worker::SwitcherRequest {
            revision: self.revision,
            content,
            style: self.style.clone(),
            output: worker::OutputSpec {
                name: output.name.clone(),
                location: output.location,
                size: output.size,
                scale: output.scale,
            },
        })
    }

    pub(crate) fn retry_render(&mut self) {
        if self.content.is_some() {
            self.render_needed = true;
        }
    }

    pub(crate) fn apply(&mut self, result: worker::SwitcherResult) -> bool {
        if result.revision != self.revision || self.content.is_none() {
            return false;
        }
        let Some(panel) = result.panel else {
            return false;
        };
        self.panel = Some(Panel {
            preview_background: smithay::backend::renderer::element::Id::new(),
            preview: self
                .content
                .as_ref()
                .and_then(|content| content.preview)
                .zip(result.preview),
            output_name: panel.output_name,
            location: panel.location,
            size: panel
                .pixel_size
                .to_logical(panel.buffer_scale, Transform::Normal),
            buffer: MemoryRenderBuffer::from_slice(
                &panel.pixels,
                Fourcc::Argb8888,
                panel.pixel_size,
                panel.buffer_scale,
                Transform::Normal,
                None,
            ),
        });
        if let Some((id, output, bounds, _)) = self.preview() {
            tracing::debug!(
                window = id.number(),
                output,
                ?bounds,
                "accepted switcher preview placement"
            );
        }
        true
    }

    pub(crate) fn preview(
        &self,
    ) -> Option<(
        crate::desktop::ViewId,
        &str,
        Rectangle<i32, Logical>,
        &smithay::backend::renderer::element::Id,
    )> {
        let panel = self.panel.as_ref()?;
        let (id, bounds) = panel.preview?;
        self.content.as_ref()?;
        Some((id, &panel.output_name, bounds, &panel.preview_background))
    }

    pub(crate) fn contains_point(&self, point: Point<f64, Logical>) -> bool {
        self.content.is_some()
            && self.panel.iter().any(|panel| {
                smithay::utils::Rectangle::new(panel.location, panel.size)
                    .to_f64()
                    .contains(point)
            })
    }

    pub(crate) fn scene_elements(&self) -> Vec<SceneElement> {
        if self.content.is_none() {
            return Vec::new();
        }
        self.panel
            .iter()
            .map(|panel| {
                SceneElement::Memory(SceneMemory {
                    overlay: SceneOverlay::Switcher,
                    buffer: panel.buffer.clone(),
                    location: panel.location,
                    output_name: panel.output_name.clone(),
                    alpha: 1.0,
                })
            })
            .collect()
    }
}

fn next_revision(revision: u64) -> u64 {
    revision.wrapping_add(1).max(1)
}

#[cfg(test)]
mod tests {
    use super::{SwitcherContent, SwitcherOverlay};
    use crate::{desktop::ViewId, notify::worker, switcher::SwitcherEntry};

    fn content(selected: usize) -> (SwitcherContent, String) {
        let entries = (0..3)
            .map(|number| {
                SwitcherEntry::new(ViewId::for_test(number), Some("window"), Some("app"), None)
            })
            .collect::<Vec<_>>();
        (
            SwitcherContent::new(&entries, selected, 0),
            "HL-1".to_owned(),
        )
    }

    fn outputs() -> Vec<worker::OutputSpec> {
        vec![worker::OutputSpec {
            name: "HL-1".to_owned(),
            location: (0, 0).into(),
            size: (1280, 720).into(),
            scale: 1.0,
        }]
    }

    /// one pixel of a rendered panel, so a test can tell a panel that is on
    /// screen from one that has only been requested
    fn rendered() -> worker::RenderedOverlay {
        worker::RenderedOverlay {
            output_name: "HL-1".to_owned(),
            location: (0, 0).into(),
            pixel_size: (2, 2).into(),
            buffer_scale: 1,
            pixels: vec![0; 16],
        }
    }

    fn install(overlay: &mut SwitcherOverlay) {
        let request = overlay
            .take_render_request(&outputs())
            .expect("a live panel should request rendering");
        assert!(overlay.apply(worker::SwitcherResult {
            revision: request.revision,
            panel: Some(rendered()),
            preview: None,
        }));
    }

    #[test]
    fn a_selection_step_keeps_the_panel_on_screen_until_its_replacement_lands() {
        let mut overlay = SwitcherOverlay::new(sweets_config::RecentWindowsConfig::default());
        assert!(!overlay.show(Some(content(1))));
        install(&mut overlay);
        assert_eq!(overlay.scene_elements().len(), 1);

        assert!(!overlay.show(Some(content(2))));
        assert_eq!(overlay.scene_elements().len(), 1);
        let failed = overlay
            .take_render_request(&outputs())
            .expect("a selection change should request rendering");
        assert!(!overlay.apply(worker::SwitcherResult {
            revision: failed.revision,
            panel: None,
            preview: None,
        }));
        assert_eq!(overlay.scene_elements().len(), 1);

        overlay.bar_changed();
        install(&mut overlay);
        assert_eq!(overlay.scene_elements().len(), 1);

        assert!(overlay.show(None));
        assert!(overlay.scene_elements().is_empty());
    }

    #[test]
    fn a_superseded_render_neither_paints_nor_re_arms() {
        let mut overlay = SwitcherOverlay::new(sweets_config::RecentWindowsConfig::default());
        overlay.show(Some(content(1)));
        let first = overlay
            .take_render_request(&outputs())
            .expect("a live panel should request rendering");

        // the walk moved on while that render was in flight
        overlay.show(Some(content(2)));
        assert!(!overlay.apply(worker::SwitcherResult {
            revision: first.revision,
            panel: Some(rendered()),
            preview: None,
        }));

        let second = overlay
            .take_render_request(&outputs())
            .expect("the newer step owes a render");
        assert!(second.revision > first.revision);
        assert!(overlay.take_render_request(&outputs()).is_none());
    }
}
