use std::{collections::VecDeque, fs::File, io::Read, os::unix::fs::OpenOptionsExt, path::Path};

use super::SwitcherIcon;

mod decode;
mod desktop;
#[cfg(test)]
mod tests;
mod theme;

const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_CACHE_BYTES: usize = 8 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 128;

/// Fallback identity carried to the raster worker.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct IconLookup {
    pub(crate) name: Option<String>,
    pub(crate) app_id: String,
}

#[derive(Clone, Eq, PartialEq)]
struct CacheKey {
    lookup: IconLookup,
    size: i32,
    scale: i32,
}

/// worker-owned theme lookup and decoded pixels
pub(super) struct IconResolver {
    paths: desktop::DataPaths,
    theme: Option<String>,
    revision: u64,
    desktops: Option<Vec<desktop::DesktopEntry>>,
    cache: VecDeque<(CacheKey, Option<SwitcherIcon>)>,
    bytes: usize,
}

impl Default for IconResolver {
    fn default() -> Self {
        Self::new(desktop::DataPaths::from_environment())
    }
}

impl IconResolver {
    fn new(paths: desktop::DataPaths) -> Self {
        Self {
            paths,
            theme: None,
            revision: 0,
            desktops: None,
            cache: VecDeque::new(),
            bytes: 0,
        }
    }

    pub(super) fn set_theme(&mut self, theme: Option<&str>, revision: u64) {
        if self.theme.as_deref() != theme || self.revision != revision {
            self.cache.clear();
            self.desktops = None;
            self.bytes = 0;
            self.theme = theme.map(str::to_owned);
            self.revision = revision;
        }
    }

    pub(super) fn resolve(
        &mut self,
        lookup: &IconLookup,
        theme: Option<&str>,
        size: i32,
        scale: i32,
    ) -> Option<SwitcherIcon> {
        if size <= 0 {
            return None;
        }
        self.set_theme(theme, self.revision);
        let theme = theme?;
        let key = CacheKey {
            lookup: lookup.clone(),
            size,
            scale,
        };
        if let Some((_, icon)) = self.cache.iter().find(|(candidate, _)| candidate == &key) {
            return icon.clone();
        }
        let icon = self.find(lookup, theme, size, scale);
        self.bytes += icon.as_ref().map_or(0, |icon| icon.pixels.len());
        self.cache.push_back((key, icon.clone()));
        while self.cache.len() > MAX_CACHE_ENTRIES || self.bytes > MAX_CACHE_BYTES {
            if let Some((_, old)) = self.cache.pop_front() {
                self.bytes -= old.as_ref().map_or(0, |icon| icon.pixels.len());
            }
        }
        icon
    }

    fn find(
        &mut self,
        lookup: &IconLookup,
        selected: &str,
        size: i32,
        scale: i32,
    ) -> Option<SwitcherIcon> {
        let edge = size.saturating_mul(scale).clamp(1, 256);
        if let Some(name) = lookup.name.as_deref().filter(|name| safe_name(name))
            && let Some(path) = theme::find(&self.paths.icons, name, selected, size, scale)
            && let Some(icon) = decode::load(&path, edge)
        {
            return Some(icon);
        }
        if !safe_name(&lookup.app_id) {
            return None;
        }
        let entries = self
            .desktops
            .get_or_insert_with(|| desktop::scan(&self.paths.data));
        let entry = desktop::matching(entries, &lookup.app_id)?;
        let path = if Path::new(&entry.icon).is_absolute() {
            Some(entry.icon.clone().into())
        } else if safe_name(&entry.icon) {
            theme::find(&self.paths.icons, &entry.icon, selected, size, scale)
        } else {
            None
        }?;
        decode::load(&path, edge)
    }
}

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !name.contains(['/', '\\'])
        && !name.contains("..")
        && !name.chars().any(char::is_control)
}

fn read_file(path: &Path) -> Option<Vec<u8>> {
    let file = File::options()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)
        .ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    file.take((MAX_FILE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_FILE_BYTES).then_some(bytes)
}
