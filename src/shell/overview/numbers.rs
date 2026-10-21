use crate::{
    desktop::overview::OverviewTile,
    notify::overview::{NumberKey, NumbersRequest, NumbersResult},
    rendering::upload::UploadLatch,
    shell::{SceneElement, ShellState, text::SceneText},
};
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::{Point, Transform},
};
use std::{collections::HashMap, rc::Rc};

#[derive(Default)]
pub(in crate::shell) struct OverviewNumbers {
    entries: HashMap<NumberKey, Entry>,
    revision: u64,
    dirty: bool,
}

#[derive(Default)]
struct Entry {
    installed: bool,
    buffer: Option<MemoryRenderBuffer>,
    uploads: HashMap<String, Rc<UploadLatch>>,
}

impl ShellState {
    pub(crate) fn take_overview_numbers_request(&mut self) -> Option<NumbersRequest> {
        if !self.overview.numbers() || !self.overview_presented() {
            return None;
        }
        let tiles = self.presented_overview()?;
        let mut wanted = Vec::new();
        for tile in tiles {
            let Some(key) = self.overview_number_key(&tile) else {
                continue;
            };
            wanted.push((key, tile.output_name));
        }
        self.overview_numbers.entries.retain(|key, entry| {
            entry.uploads.retain(|output, _| {
                wanted
                    .iter()
                    .any(|(candidate, name)| candidate == key && name == output)
            });
            wanted.iter().any(|(candidate, _)| candidate == key)
        });
        for (key, output) in wanted {
            if let std::collections::hash_map::Entry::Vacant(entry) =
                self.overview_numbers.entries.entry(key)
            {
                entry.insert(Entry::default());
                self.overview_numbers.dirty = true;
            }
            if let Some(entry) = self.overview_numbers.entries.get_mut(&key) {
                entry.uploads.entry(output).or_default();
            }
        }
        if !std::mem::take(&mut self.overview_numbers.dirty) {
            return None;
        }
        let keys = self
            .overview_numbers
            .entries
            .iter()
            .filter(|(_, entry)| !entry.installed)
            .map(|(key, _)| *key)
            .collect::<Vec<_>>();
        self.overview_numbers.revision = self.overview_numbers.revision.wrapping_add(1);
        (!keys.is_empty()).then_some(NumbersRequest {
            revision: self.overview_numbers.revision,
            keys,
        })
    }

    pub(crate) fn retry_overview_numbers(&mut self) {
        self.overview_numbers.dirty = true;
    }

    pub(crate) fn apply_overview_numbers(&mut self, result: NumbersResult) -> bool {
        let mut changed = false;
        for (key, pixels) in result.labels {
            let Some(entry) = self.overview_numbers.entries.get_mut(&key) else {
                continue;
            };
            if entry.installed {
                continue;
            }
            entry.installed = true;
            if let Some(pixels) = pixels {
                entry.buffer = Some(MemoryRenderBuffer::from_slice(
                    &pixels,
                    Fourcc::Argb8888,
                    (32 * key.scale, 32 * key.scale),
                    key.scale,
                    Transform::Normal,
                    None,
                ));
                changed = true;
            }
        }
        changed && self.overview.numbers() && self.overview_presented()
    }

    fn overview_number_key(&self, tile: &OverviewTile) -> Option<NumberKey> {
        let (_, scale) = self
            .overview_scales
            .iter()
            .find(|(name, _)| *name == tile.output_name)?;
        Some(NumberKey {
            number: tile.workspace.number(),
            scale: scale.ceil().clamp(1.0, 4.0) as i32,
        })
    }

    pub(in crate::shell) fn overview_number_elements(
        &self,
        tiles: &[OverviewTile],
        pending: bool,
    ) -> Vec<SceneElement> {
        if !self.overview.numbers() {
            return Vec::new();
        }
        tiles
            .iter()
            .filter_map(|tile| {
                let key = self.overview_number_key(tile)?;
                let entry = self.overview_numbers.entries.get(&key)?;
                let bounds = self.desktop.overview_output_bounds(&tile.output_name)?;
                let tile_rect = tile.projection.tile_logical(bounds);
                let clip = smithay::utils::Rectangle::new(
                    tile_rect.loc.to_i32_round(),
                    tile_rect.size.to_i32_round(),
                );
                let location = clip.loc + Point::from((8, 8));
                let clip = tile
                    .projection
                    .viewport
                    .map_or(Some(clip), |viewport| clip.intersection(viewport))?;
                Some(SceneElement::Text(SceneText {
                    buffer: entry.buffer.clone()?,
                    location,
                    clip,
                    alpha: self.overview_progress(&tile.output_name, pending),
                    output_name: tile.output_name.clone(),
                    special: false,
                    upload: entry.uploads.get(&tile.output_name)?.clone(),
                    blocked: Vec::new(),
                }))
            })
            .collect()
    }
}
