use std::collections::HashMap;

use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::{Logical, Point, Transform},
};
use sweets_config::{Binding, BindingModeSet};

use super::{bounded_text, worker};
use crate::shell::{SceneElement, SceneMemory, SceneOverlay};

const TRIGGER_BYTES: usize = 192;
const LABEL_BYTES: usize = 128;
const ELLIPSIS: &str = "…";

/// bounded plain text the overlay lists for one binding set
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BindingsContent {
    pub(crate) mode: Option<String>,
    pub(crate) groups: Vec<BindingsGroup>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BindingsGroup {
    pub(crate) heading: Option<String>,
    pub(crate) rows: Vec<BindingsRow>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BindingsRow {
    pub(crate) trigger: String,
    pub(crate) label: String,
    /// whether the label is the user's own description rather than the action
    pub(crate) described: bool,
}

impl BindingsContent {
    pub(crate) fn row_count(&self) -> usize {
        self.groups.iter().map(|group| group.rows.len()).sum()
    }

    pub(crate) fn new(mode: Option<&str>, bindings: &[Binding], modes: &[BindingModeSet]) -> Self {
        let row = |binding: &Binding| {
            let (label, described) = match binding.description() {
                Some(description) => (description.as_str().to_owned(), true),
                None => (action_text(binding, modes), false),
            };
            BindingsRow {
                trigger: bounded_text(&binding.display_trigger_text(), TRIGGER_BYTES, ELLIPSIS),
                label: bounded_text(&label, LABEL_BYTES, ELLIPSIS),
                described,
            }
        };
        let mut positions = HashMap::new();
        let mut groups = Vec::<BindingsGroup>::new();
        let mut uncategorized = Vec::new();
        for binding in bindings.iter().filter(|binding| binding.show_in_overlay()) {
            if let Some(category) = binding.category() {
                let position = positions.entry(category).or_insert_with(|| {
                    groups.push(BindingsGroup {
                        heading: Some(category.to_owned()),
                        rows: Vec::new(),
                    });
                    groups.len() - 1
                });
                groups[*position].rows.push(row(binding));
            } else {
                uncategorized.push(row(binding));
            }
        }
        if !uncategorized.is_empty() {
            if let Some(&position) = positions.get("Other") {
                groups[position].rows.append(&mut uncategorized);
            } else {
                groups.push(BindingsGroup {
                    heading: (!groups.is_empty()).then(|| "Other".to_owned()),
                    rows: uncategorized,
                });
            }
        }
        for group in &mut groups {
            group.rows.sort_by_key(|row| !row.described);
        }
        Self {
            mode: mode.map(str::to_owned),
            groups,
        }
    }
}

/// the action as `sweets.bind` spells it, followed by its argument
fn action_text(binding: &Binding, modes: &[BindingModeSet]) -> String {
    let describe = |action: &sweets_config::BindingAction| match action.argument_text(modes) {
        Some(argument) => format!("{} {argument}", action.name()),
        None => action.name().to_owned(),
    };
    let short = describe(binding.action());
    if let Some(release) = binding.release() {
        return format!("{short} / release: {}", describe(release));
    }
    match binding.hold() {
        Some(hold) => format!(
            "{short} / hold {} ms: {}",
            hold.after().as_millis(),
            describe(hold.action())
        ),
        None => short,
    }
}

pub(crate) struct BindingsOverlay {
    revision: u64,
    content: Option<BindingsContent>,
    style: sweets_config::BindingsOverlayConfig,
    output: Option<String>,
    render_needed: bool,
    dismissal_armed: bool,
    panel: Option<Panel>,
}

struct Panel {
    output_name: String,
    location: Point<i32, Logical>,
    size: smithay::utils::Size<i32, Logical>,
    buffer: MemoryRenderBuffer,
}

impl BindingsOverlay {
    pub(crate) fn new(style: sweets_config::BindingsOverlayConfig) -> Self {
        Self {
            revision: 0,
            content: None,
            style,
            output: None,
            render_needed: false,
            dismissal_armed: false,
            panel: None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.content.is_some()
    }

    pub(crate) fn output(&self) -> Option<&str> {
        self.output.as_deref()
    }

    /// shows the list on one output, or clears it. Returns whether the display
    /// changed and therefore owes a redraw
    pub(crate) fn show(&mut self, content: Option<(BindingsContent, String)>) -> bool {
        let (content, output) = match content {
            Some((content, output)) => (Some(content), Some(output)),
            None => (None, None),
        };
        if content == self.content && output == self.output {
            return false;
        }
        self.revision = next_revision(self.revision);
        self.render_needed = content.is_some();
        if content.is_none() {
            self.dismissal_armed = false;
        }
        let retire = content.is_none() || output != self.output;
        let had_pixels = self.panel.is_some();
        if retire {
            self.panel = None;
        }
        self.content = content;
        self.output = output;
        retire && had_pixels
    }

    pub(crate) fn arm_dismissal(&mut self) {
        if self.is_open() {
            self.dismissal_armed = true;
        }
    }

    pub(crate) fn take_dismissal(&mut self) -> bool {
        std::mem::take(&mut self.dismissal_armed)
    }

    pub(crate) fn replace_style(&mut self, style: &sweets_config::BindingsOverlayConfig) {
        if &self.style == style {
            return;
        }
        self.style = style.clone();
        self.rerender();
    }

    pub(crate) fn rerender(&mut self) {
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
        outputs: Vec<worker::IndicatorOutputSpec>,
    ) -> Option<worker::BindingsRequest> {
        if !self.render_needed {
            return None;
        }
        let content = self.content.clone()?;
        let wanted = self.output.as_deref()?;
        let output = outputs
            .into_iter()
            .find(|spec| spec.output.name == wanted)?;
        self.render_needed = false;
        Some(worker::BindingsRequest {
            revision: self.revision,
            content,
            style: self.style.clone(),
            output,
        })
    }

    pub(crate) fn retry_render(&mut self) {
        if self.content.is_some() {
            self.render_needed = true;
        }
    }

    pub(crate) fn apply(&mut self, result: worker::BindingsResult) -> bool {
        if result.revision != self.revision || self.content.is_none() {
            return false;
        }
        // a failed render keeps whatever panel is already on screen
        let Some(panel) = result.panel else {
            return false;
        };
        self.panel = Some(Panel {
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
        true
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
                    overlay: SceneOverlay::Bindings,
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
    use super::{BindingsContent, BindingsGroup, BindingsOverlay, BindingsRow};
    use crate::notify::worker;

    #[test]
    fn hidden_bindings_do_not_take_rows_or_change_description_order() {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/sweets.lua"),
            br#"
                sweets.bind("F1", "close", { show_in_overlay = false, description = "Hidden", category = "Hidden" })
                sweets.bind("F2", "close", { show_in_overlay = false })
                sweets.bind("F3", "close")
                sweets.bind("F4", "close", { description = "Visible" })
            "#,
        )
        .expect("valid overlay configuration");
        let content = BindingsContent::new(None, config.bindings(), config.binding_modes());
        let [group] = content.groups.as_slice() else {
            panic!("expected a flat list");
        };
        assert_eq!(group.heading, None);
        assert_eq!(group.rows.len(), config.bindings().len() - 2);
        assert_eq!(
            group.rows.first().map(|row| row.label.as_str()),
            Some("Visible")
        );
        assert!(group.rows.iter().any(|row| row.trigger == "F3"));
        assert!(
            !group
                .rows
                .iter()
                .any(|row| row.trigger == "F1" || row.trigger == "F2")
        );
    }

    #[test]
    fn groups_follow_first_appearance_and_keep_described_bindings_first() {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/sweets.lua"),
            br#"
                sweets.bind("F1", "close", { category = "Windows" })
                sweets.bind_mouse("BTN_SIDE", "close", { category = "Focus" })
                sweets.bind_scroll("ScrollDown", "close", { category = "Windows", description = "Close" })
                sweets.bind("F4", "close", { description = "Uncategorized" })
            "#,
        )
        .expect("valid categorized bindings");
        let content = BindingsContent::new(None, config.bindings(), config.binding_modes());
        let [windows, focus, other] = content.groups.as_slice() else {
            panic!("expected Windows, Focus, and Other");
        };
        assert_eq!(windows.heading.as_deref(), Some("Windows"));
        assert_eq!(windows.rows[0].label, "Close");
        assert_eq!(windows.rows[1].trigger, "F1");
        assert_eq!(focus.heading.as_deref(), Some("Focus"));
        assert_eq!(other.heading.as_deref(), Some("Other"));
        assert_eq!(other.rows[0].label, "Uncategorized");
    }

    fn content(mode: Option<&str>) -> (BindingsContent, String) {
        let row = BindingsRow {
            trigger: "SUPER+SHIFT+slash".to_owned(),
            label: "show_bindings".to_owned(),
            described: false,
        };
        (
            BindingsContent {
                mode: mode.map(str::to_owned),
                groups: vec![BindingsGroup {
                    heading: None,
                    rows: vec![row],
                }],
            },
            "HL-1".to_owned(),
        )
    }

    fn install(overlay: &mut BindingsOverlay) {
        let output = worker::IndicatorOutputSpec {
            output: worker::OutputSpec {
                name: "HL-1".to_owned(),
                location: (0, 0).into(),
                size: (1280, 720).into(),
                scale: 1.0,
            },
            top_inset: 0,
            bottom_inset: 0,
        };
        let request = overlay
            .take_render_request(vec![output])
            .expect("an open list should request rendering");
        assert!(overlay.apply(worker::BindingsResult {
            revision: request.revision,
            panel: Some(worker::RenderedOverlay {
                output_name: "HL-1".to_owned(),
                location: (0, 0).into(),
                pixel_size: (2, 2).into(),
                buffer_scale: 1,
                pixels: vec![0; 16],
            }),
        }));
    }

    #[test]
    fn a_new_set_keeps_the_list_on_screen_until_its_replacement_lands() {
        let mut overlay = BindingsOverlay::new(sweets_config::BindingsOverlayConfig::default());
        // the press that opens the list must not close it
        overlay.arm_dismissal();
        assert!(!overlay.show(Some(content(None))));
        assert!(!overlay.take_dismissal());
        install(&mut overlay);

        // entering a mode lists another set in place, owing no blank frame
        assert!(!overlay.show(Some(content(Some("resize")))));
        assert_eq!(overlay.scene_elements().len(), 1);
        install(&mut overlay);

        overlay.arm_dismissal();
        assert!(overlay.take_dismissal());
        assert!(overlay.show(None));
        assert!(overlay.scene_elements().is_empty());
    }
}
