use crate::{
    capture::ScenePurpose,
    desktop::TabBar,
    layout::LayoutRect,
    notify::{
        SwitcherIcon,
        tabs::{TabRasterId, TabRasterKey, TabRasterRequest, TabsRequest, TabsResult},
        worker::OutputSpec,
    },
    rendering::upload::UploadLatch,
    shell::{SceneElement, ShellState, ViewIconPixels},
};
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::{Logical, Point, Rectangle, Transform},
};
use std::{collections::HashMap, rc::Rc};

const MAX_LABELS: usize = 256;
const MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub(in crate::shell) struct TabTextCache {
    entries: HashMap<TabRasterId, Entry>,
    revision: u64,
    dirty: bool,
}

struct Entry {
    desired: TabRasterRequest,
    installed: Option<TabRasterKey>,
    buffer: Option<MemoryRenderBuffer>,
    upload: Rc<UploadLatch>,
}

#[derive(Clone)]
pub(crate) struct SceneTabText {
    pub(crate) buffer: MemoryRenderBuffer,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) clip: Rectangle<i32, Logical>,
    pub(crate) alpha: f32,
    pub(crate) output_name: String,
    pub(crate) special: bool,
    pub(crate) upload: Rc<UploadLatch>,
    pub(crate) blocked: Vec<sweets_config::BlockOutFrom>,
}

impl SceneTabText {
    pub(in crate::shell) fn project(
        &mut self,
        anchor: LayoutRect,
        scale: f64,
        offset: (i32, i32),
        alpha: f32,
    ) {
        let rect = LayoutRect::new(self.clip.loc.into(), self.clip.size.into());
        if let Some(rect) =
            super::super::transition::motion::transform_layout_rect(rect, anchor, scale, offset)
        {
            self.clip = Rectangle::new(rect.location.into(), rect.size.into());
            self.location = self.clip.loc;
        } else {
            self.clip.size = (0, 0).into();
        }
        self.alpha *= alpha;
    }

    pub(crate) fn allowed(&self, purpose: ScenePurpose) -> bool {
        !self.blocked.iter().any(|rule| purpose.blocks(*rule))
    }
}

impl TabTextCache {
    fn apply(&mut self, result: TabsResult) -> bool {
        let mut changed = false;
        for label in result.labels {
            let Some(entry) = self.entries.get_mut(&label.id) else {
                continue;
            };
            if entry.desired.key != label.key || entry.installed.as_ref() == Some(&label.key) {
                continue;
            }
            if let Some(pixels) = label.pixels {
                entry.buffer = Some(MemoryRenderBuffer::from_slice(
                    &pixels,
                    Fourcc::Argb8888,
                    (
                        label.key.width * label.key.scale,
                        label.key.height * label.key.scale,
                    ),
                    label.key.scale,
                    Transform::Normal,
                    None,
                ));
                changed = true;
            }
            entry.installed = Some(label.key);
        }
        changed
    }
}

impl ShellState {
    pub(crate) fn take_tab_text_request(&mut self, outputs: &[OutputSpec]) -> Option<TabsRequest> {
        self.refresh_tab_text(outputs);
        if !self.tab_text.dirty {
            return None;
        }
        self.tab_text.dirty = false;
        self.tab_text.revision = self.tab_text.revision.wrapping_add(1).max(1);
        let labels = self
            .tab_text
            .entries
            .values()
            .filter(|entry| entry.installed.as_ref() != Some(&entry.desired.key))
            .map(|entry| entry.desired.clone())
            .collect::<Vec<_>>();
        (!labels.is_empty()).then_some(TabsRequest {
            revision: self.tab_text.revision,
            labels,
        })
    }

    pub(crate) fn retry_tab_text_render(&mut self) {
        self.tab_text.dirty = true;
    }

    pub(crate) fn apply_tab_text_result(&mut self, result: TabsResult) -> bool {
        self.tab_text.apply(result)
    }

    fn refresh_tab_text(&mut self, outputs: &[OutputSpec]) {
        let bars = self
            .visual_presentation_order()
            .into_iter()
            .filter_map(|id| Some((self.presented_tab_bar(id)?, self.presented_target(id)?.0)))
            .collect::<Vec<_>>();
        let mut wanted = Vec::new();
        let mut bytes = 0;
        let focused = self.visually_focused_view();
        for (bar, outer) in bars {
            for output in outputs {
                let scale = output.scale.ceil().clamp(1.0, 16.0) as i32;
                for (index, member) in bar.members.iter().enumerate() {
                    let Some(view) = self.views.iter().find(|view| view.id() == *member) else {
                        continue;
                    };
                    let rectangle = super::tab_rectangle(&bar, outer, index);
                    let width = rectangle.size.0.clamp(1, 16_384 / scale);
                    let height = rectangle.size.1.clamp(1, 128);
                    let cost = (width * height * scale * scale * 4) as usize;
                    if wanted.len() == MAX_LABELS || bytes + cost > MAX_BYTES {
                        continue;
                    }
                    bytes += cost;
                    let metadata = view.metadata();
                    let title = metadata
                        .title
                        .as_deref()
                        .filter(|title| !title.is_empty())
                        .or(metadata.app_id.as_deref())
                        .unwrap_or("Window");
                    let title = crate::notify::bounded_text(title, 512, "…")
                        .chars()
                        .map(|c| if c.is_control() { ' ' } else { c })
                        .collect();
                    let icon = bar
                        .config
                        .icons()
                        .then_some(metadata.icon.as_ref())
                        .flatten();
                    let icon_pixels = icon.and_then(|icon| {
                        icon.buffers()
                            .iter()
                            .filter_map(|buffer| match buffer.pixels() {
                                ViewIconPixels::Retained(pixels) => Some(SwitcherIcon {
                                    edge: buffer.size(),
                                    pixels: pixels.clone(),
                                }),
                                _ => None,
                            })
                            .min_by_key(|icon| (icon.edge - height * scale).abs())
                    });
                    let state =
                        super::tab_state(&bar, *member, focused, self.desktop.is_urgent(*member));
                    wanted.push(TabRasterRequest {
                        id: TabRasterId {
                            group: bar.group,
                            member: *member,
                            output: output.name.clone(),
                        },
                        key: TabRasterKey {
                            title,
                            font: bar.config.font().to_owned(),
                            color: bar.config.text()[state],
                            align: bar.config.align(),
                            width,
                            height,
                            scale,
                            output_scale: output.scale.to_bits(),
                            theme: self.icon_theme.clone(),
                            theme_revision: self.icon_theme_revision,
                            lookup: bar.config.icons().then(|| crate::notify::IconLookup {
                                name: icon
                                    .and_then(|i| i.name())
                                    .filter(|name| name.len() <= 256)
                                    .map(str::to_owned),
                                app_id: metadata
                                    .app_id
                                    .as_deref()
                                    .filter(|name| name.len() <= 256)
                                    .unwrap_or_default()
                                    .to_owned(),
                            }),
                            icon_revision: icon
                                .filter(|_| icon_pixels.is_some())
                                .map(|icon| icon.revision()),
                        },
                        icon: icon_pixels,
                    });
                }
            }
        }
        self.tab_text
            .entries
            .retain(|id, _| wanted.iter().any(|request| &request.id == id));
        for request in wanted {
            if let Some(entry) = self.tab_text.entries.get_mut(&request.id) {
                if entry.desired.key != request.key {
                    entry.desired = request;
                    self.tab_text.dirty = true;
                }
            } else {
                self.tab_text.entries.insert(
                    request.id.clone(),
                    Entry {
                        desired: request,
                        installed: None,
                        buffer: None,
                        upload: Rc::default(),
                    },
                );
                self.tab_text.dirty = true;
            }
        }
    }

    pub(in crate::shell) fn tab_labels_blocked(&self, bar: &TabBar, purpose: ScenePurpose) -> bool {
        self.tab_block_rules(bar)
            .iter()
            .any(|rule| purpose.blocks(*rule))
    }

    fn tab_block_rules(&self, bar: &TabBar) -> Vec<sweets_config::BlockOutFrom> {
        bar.all_members
            .iter()
            .map(|id| self.view_block_out_from(*id))
            .collect()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "labels share the complete chrome placement"
    )]
    pub(in crate::shell) fn tab_text_elements(
        &self,
        bar: &TabBar,
        outer: LayoutRect,
        owner_output: &str,
        confined: bool,
        special: bool,
        clip: Option<Rectangle<i32, Logical>>,
        transform: Option<(LayoutRect, f64, (i32, i32), f32)>,
    ) -> Vec<SceneElement> {
        let blocked = self.tab_block_rules(bar);
        self.tab_text
            .entries
            .iter()
            .filter_map(|(id, entry)| {
                if id.group != bar.group || (confined && id.output != owner_output) {
                    return None;
                }
                let index = bar.members.iter().position(|member| *member == id.member)?;
                let rect = super::tab_rectangle(bar, outer, index);
                let mut text = SceneTabText {
                    buffer: entry.buffer.clone()?,
                    location: rect.location.into(),
                    clip: Rectangle::new(rect.location.into(), rect.size.into()),
                    alpha: 1.0,
                    output_name: id.output.clone(),
                    special,
                    upload: entry.upload.clone(),
                    blocked: blocked.clone(),
                };
                if let Some((anchor, scale, offset, alpha)) = transform {
                    text.project(anchor, scale, offset, alpha);
                }
                if let Some(clip) = clip {
                    text.clip = text.clip.intersection(clip)?;
                }
                Some(SceneElement::TabText(text))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
