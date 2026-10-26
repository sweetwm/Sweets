//! stable window labels for one explicit Overview selection session

mod geometry;
mod raster;
#[cfg(test)]
mod tests;

use crate::{desktop::ViewId, shell::ShellState};

pub(in crate::shell) use raster::HintRasters;

const MAX_HINTS: usize = 256;

#[derive(Default)]
pub(in crate::shell) struct OverviewHints {
    entries: Vec<(ViewId, String)>,
    prefix: String,
    active: bool,
}

impl ShellState {
    pub(crate) fn overview_hints_active(&self) -> bool {
        self.overview_hints.active
    }

    pub(crate) fn cancel_overview_hints(&mut self) -> bool {
        if !std::mem::take(&mut self.overview_hints.active) {
            return false;
        }
        self.overview_hints.entries.clear();
        self.overview_hints.prefix.clear();
        self.overview_hint_rasters.clear();
        tracing::debug!("cancelled Overview window hints");
        true
    }

    pub(crate) fn toggle_overview_hints(&mut self) -> bool {
        if self.cancel_overview_hints() {
            return true;
        }
        if !self.overview_open() || self.overview_drag.is_some() {
            tracing::debug!("Overview window hints refused outside an open idle Overview");
            return false;
        }
        let Some(tiles) = self.presented_overview() else {
            tracing::debug!("Overview window hints refused before a presented grid");
            return false;
        };
        let targets = self.overview_hint_targets(&tiles, false);
        if targets.is_empty() || targets.len() > MAX_HINTS {
            tracing::debug!(
                count = targets.len(),
                "Overview window hints refused for target count"
            );
            return false;
        }
        let labels = labels(targets.len(), self.overview.hint_keys());
        self.overview_hints.entries = targets
            .into_iter()
            .map(|target| target.view)
            .zip(labels)
            .collect();
        self.overview_hints.active = true;
        tracing::debug!(
            count = self.overview_hints.entries.len(),
            "started Overview window hints"
        );
        true
    }

    pub(crate) fn type_overview_hint(&mut self, key: u32) -> Option<ViewId> {
        if !self.overview_hints.active {
            return None;
        }
        match key {
            xkbcommon::xkb::keysyms::KEY_Escape => {
                self.cancel_overview_hints();
                return None;
            }
            xkbcommon::xkb::keysyms::KEY_BackSpace => {
                self.overview_hints.prefix.pop();
                return None;
            }
            _ => {}
        }
        let letter = char::from_u32(key).filter(char::is_ascii_lowercase)?;
        let mut prefix = self.overview_hints.prefix.clone();
        prefix.push(letter);
        let tiles = self.presented_overview().unwrap_or_default();
        let targets = self.overview_hint_targets(&tiles, false);
        let candidates = self
            .overview_hints
            .entries
            .iter()
            .filter(|(view, label)| {
                label.starts_with(&prefix) && targets.iter().any(|target| target.view == *view)
            })
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            tracing::debug!(%prefix, "Overview hint key has no visible target");
            return None;
        }
        if let Some((view, _)) = candidates.iter().find(|(_, label)| *label == prefix) {
            let view = *view;
            if !self.overview_hint_ready(view, &targets) {
                tracing::debug!(
                    ?view,
                    "Overview hint selection refused before its label is ready"
                );
                return None;
            }
            self.cancel_overview_hints();
            tracing::debug!(?view, "selected Overview window hint");
            return Some(view);
        }
        self.overview_hints.prefix = prefix;
        None
    }
}

fn labels(count: usize, alphabet: &str) -> Vec<String> {
    let mut width = 1;
    let mut capacity = alphabet.len();
    while capacity < count {
        capacity *= alphabet.len();
        width += 1;
    }
    (0..count)
        .map(|mut index| {
            let mut label = vec![b'a'; width];
            for letter in label.iter_mut().rev() {
                // The validated alphabet has at least two ASCII letters.
                *letter = alphabet.as_bytes()[index % alphabet.len()];
                index /= alphabet.len();
            }
            String::from_utf8(label).unwrap_or_default()
        })
        .collect()
}
