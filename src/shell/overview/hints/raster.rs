use std::{collections::HashMap, rc::Rc};

use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::{Point, Transform},
};

use super::geometry::HintTarget;
use crate::{
    capture::ScenePurpose,
    desktop::{ViewId, overview::OverviewTile},
    notify::hints::{HintKey, HintsRequest, HintsResult},
    rendering::upload::UploadLatch,
    shell::{SceneElement, ShellState, text::SceneText},
};

#[derive(Default)]
pub(in crate::shell) struct HintRasters {
    revision: u64,
    entries: HashMap<(HintKey, String), Entry>,
    dirty: bool,
}

#[derive(Default)]
struct Entry {
    installed: bool,
    buffer: Option<MemoryRenderBuffer>,
    upload: Rc<UploadLatch>,
}

impl HintRasters {
    pub(super) fn clear(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.entries.clear();
        self.dirty = false;
    }
}

impl ShellState {
    fn hint_key(&self, view: ViewId, output: &str) -> Option<HintKey> {
        let (_, label) = self
            .overview_hints
            .entries
            .iter()
            .find(|(id, _)| *id == view)?;
        let (_, scale) = self
            .overview_scales
            .iter()
            .find(|(name, _)| name == output)?;
        Some(HintKey {
            text: label.clone(),
            scale: scale.ceil().clamp(1.0, 4.0) as i32,
        })
    }

    pub(super) fn overview_hint_ready(&self, view: ViewId, targets: &[HintTarget]) -> bool {
        targets
            .iter()
            .filter(|target| target.view == view)
            .any(|target| {
                self.hint_key(view, &target.output).is_some_and(|key| {
                    if target.clip.size.w < key.width() {
                        return false;
                    }
                    self.overview_hint_rasters
                        .entries
                        .get(&(key, target.output.clone()))
                        .is_some_and(|entry| entry.buffer.is_some())
                })
            })
    }

    pub(crate) fn take_overview_hints_request(&mut self) -> Option<HintsRequest> {
        if !self.overview_hints.active {
            return None;
        }
        let tiles = self.presented_overview().unwrap_or_default();
        let targets = self.overview_hint_targets(&tiles, false);
        let wanted = targets
            .iter()
            .filter_map(|target| {
                let key = self.hint_key(target.view, &target.output)?;
                Some((key, target.output.clone()))
            })
            .collect::<Vec<_>>();
        self.overview_hint_rasters
            .entries
            .retain(|key, _| wanted.contains(key));
        for key in wanted {
            if let std::collections::hash_map::Entry::Vacant(entry) =
                self.overview_hint_rasters.entries.entry(key)
            {
                entry.insert(Entry::default());
                self.overview_hint_rasters.dirty = true;
            }
        }
        if !std::mem::take(&mut self.overview_hint_rasters.dirty) {
            return None;
        }
        let mut keys = Vec::new();
        for ((key, _), entry) in &self.overview_hint_rasters.entries {
            if !entry.installed && !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        self.overview_hint_rasters.revision = self.overview_hint_rasters.revision.wrapping_add(1);
        (!keys.is_empty()).then_some(HintsRequest {
            revision: self.overview_hint_rasters.revision,
            keys,
        })
    }

    pub(crate) fn retry_overview_hints(&mut self) {
        self.overview_hint_rasters.dirty = true;
    }

    pub(crate) fn apply_overview_hints(&mut self, result: HintsResult) -> bool {
        if result.revision != self.overview_hint_rasters.revision || !self.overview_hints.active {
            return false;
        }
        let mut changed = false;
        for ((key, _), entry) in &mut self.overview_hint_rasters.entries {
            let Some((_, pixels)) = result.labels.iter().find(|(candidate, _)| candidate == key)
            else {
                continue;
            };
            if entry.installed {
                continue;
            }
            entry.installed = true;
            if let Some(pixels) = pixels {
                entry.buffer = Some(MemoryRenderBuffer::from_slice(
                    pixels,
                    Fourcc::Argb8888,
                    (key.width() * key.scale, 28 * key.scale),
                    key.scale,
                    Transform::Normal,
                    None,
                ));
                changed = true;
            }
        }
        changed
    }

    pub(in crate::shell) fn overview_hint_elements(
        &self,
        tiles: &[OverviewTile],
        purpose: ScenePurpose,
    ) -> Vec<SceneElement> {
        if !self.overview_hints.active || !self.overview_open() {
            return Vec::new();
        }
        self.overview_hint_targets(tiles, !purpose.may_block())
            .into_iter()
            .filter_map(|target| {
                let (_, label) = self
                    .overview_hints
                    .entries
                    .iter()
                    .find(|(id, _)| *id == target.view)?;
                if !label.starts_with(&self.overview_hints.prefix) {
                    return None;
                }
                if purpose.blocks(self.view_block_out_from(target.view)) {
                    return None;
                }
                let key = self.hint_key(target.view, &target.output)?;
                let entry = self
                    .overview_hint_rasters
                    .entries
                    .get(&(key.clone(), target.output.clone()))?;
                if target.clip.size.w < key.width() {
                    return None;
                }
                let location = target.clip.loc
                    + Point::from((
                        (target.clip.size.w - key.width()) / 2,
                        (target.clip.size.h - 28) / 2,
                    ));
                Some(SceneElement::Text(SceneText {
                    buffer: entry.buffer.clone()?,
                    location,
                    clip: target.clip,
                    alpha: self.overview_progress(&target.output, !purpose.may_block()),
                    output_name: target.output,
                    special: false,
                    upload: entry.upload.clone(),
                    blocked: Vec::new(),
                }))
            })
            .collect()
    }
}
