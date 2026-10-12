use serde::{Deserialize, Serialize};

use crate::layout::LayoutRect;

/// least recently saved entries are evicted past this
pub(crate) const ENTRY_LIMIT: usize = 256;
const KEY_BYTES: usize = 512;
const COORDINATE_LIMIT: i32 = 16384;

/// one app's floating rectangle on one output, relative to its work area
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    app: String,
    output: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Entry {
    fn new(app: &str, output: &str, rect: LayoutRect) -> Self {
        Self {
            app: app.to_owned(),
            output: output.to_owned(),
            x: rect.location.0,
            y: rect.location.1,
            width: rect.size.0,
            height: rect.size.1,
        }
    }

    fn is_for(&self, app: &str, output: &str) -> bool {
        self.app == app && self.output == output
    }

    fn rect(&self) -> LayoutRect {
        LayoutRect::new((self.x, self.y), (self.width, self.height))
    }

    /// the state file is untrusted, so every loaded entry passes this
    pub(super) fn is_valid(&self) -> bool {
        let key = |value: &str| !value.is_empty() && value.len() <= KEY_BYTES;
        key(&self.app)
            && key(&self.output)
            && (0..=COORDINATE_LIMIT).contains(&self.x)
            && (0..=COORDINATE_LIMIT).contains(&self.y)
            && (1..=COORDINATE_LIMIT).contains(&self.width)
            && (1..=COORDINATE_LIMIT).contains(&self.height)
    }
}

/// the one runtime owner of remembered rectangles, most recently saved first
#[derive(Debug, Default)]
pub(crate) struct RememberedGeometry {
    entries: Vec<Entry>,
    changed: bool,
}

impl RememberedGeometry {
    /// keeps the first valid entry for each key, up to the limit
    pub(crate) fn from_entries(loaded: Vec<Entry>) -> Self {
        let mut entries: Vec<Entry> = Vec::with_capacity(loaded.len().min(ENTRY_LIMIT));
        for entry in loaded {
            if entries.len() == ENTRY_LIMIT {
                break;
            }
            if entry.is_valid()
                && !entries
                    .iter()
                    .any(|kept| kept.is_for(&entry.app, &entry.output))
            {
                entries.push(entry);
            }
        }
        Self {
            entries,
            changed: false,
        }
    }

    pub(crate) fn get(&self, app: &str, output: &str) -> Option<LayoutRect> {
        self.entries
            .iter()
            .find(|entry| entry.is_for(app, output))
            .map(Entry::rect)
    }

    pub(crate) fn remember(&mut self, app: &str, output: &str, rect: LayoutRect) {
        let entry = Entry::new(app, output, rect);
        if !entry.is_valid() || self.entries.first() == Some(&entry) {
            return;
        }
        self.entries.retain(|kept| !kept.is_for(app, output));
        self.entries.insert(0, entry);
        self.entries.truncate(ENTRY_LIMIT);
        self.changed = true;
    }

    pub(crate) fn forget(&mut self, app: &str, output: &str) {
        let before = self.entries.len();
        self.entries.retain(|kept| !kept.is_for(app, output));
        self.changed |= self.entries.len() != before;
    }

    /// the entries to persist, once per change
    pub(crate) fn take_changes(&mut self) -> Option<Vec<Entry>> {
        std::mem::take(&mut self.changed).then(|| self.entries.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{ENTRY_LIMIT, RememberedGeometry};
    use crate::layout::LayoutRect;

    #[test]
    fn eviction_keeps_the_most_recently_saved_entries() {
        let mut store = RememberedGeometry::default();
        let rect = LayoutRect::new((10, 20), (300, 200));
        for index in 0..=ENTRY_LIMIT {
            store.remember(&format!("app-{index}"), "edid:A/B/C", rect);
        }
        store.remember("app-1", "edid:A/B/C", rect);
        assert!(store.get("app-0", "edid:A/B/C").is_none());
        assert!(store.get("app-1", "edid:A/B/C").is_some());
        assert!(
            store
                .get(&format!("app-{ENTRY_LIMIT}"), "edid:A/B/C")
                .is_some()
        );
        let saved = store.take_changes().expect("changes are pending");
        assert_eq!(saved.len(), ENTRY_LIMIT);
        assert!(store.take_changes().is_none());
    }
}
