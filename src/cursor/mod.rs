mod asset;
mod decoder;
mod worker;
mod x11;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

use smithay::input::pointer::CursorIcon;
use tracing::{debug, warn};

pub(crate) use asset::CursorThemeSnapshot;
use asset::{CursorAsset, CursorCacheKey};
use worker::CursorLoadOutcome;
pub(crate) use worker::CursorLoader;
pub(crate) use worker::{CursorLoadResult, CursorWorker};

const CACHE_ENTRY_LIMIT: usize = 64;
const CACHE_BYTE_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CursorTimerUpdate {
    Unchanged,
    Cancel,
    Schedule { revision: u64, delay: Duration },
}

pub(crate) struct CursorThemeState {
    loader: CursorLoader,
    theme: Arc<str>,
    size: u16,
    generation: u64,
    assets: Arc<HashMap<CursorCacheKey, Arc<CursorAsset>>>,
    pending: HashSet<CursorCacheKey>,
    missing: HashSet<CursorCacheKey>,
    order: VecDeque<CursorCacheKey>,
    cache_bytes: usize,
    started_at: Instant,
    timer_revision: u64,
    timer_armed: bool,
    timer_key: Option<CursorCacheKey>,
    timer_update: CursorTimerUpdate,
}

impl CursorThemeState {
    pub(crate) fn new(config: &sweets_config::CursorConfig, loader: CursorLoader) -> Self {
        Self {
            loader,
            theme: resolved_theme(config),
            size: config.size(),
            generation: 1,
            assets: Arc::new(HashMap::new()),
            pending: HashSet::new(),
            missing: HashSet::new(),
            order: VecDeque::new(),
            cache_bytes: 0,
            started_at: Instant::now(),
            timer_revision: 0,
            timer_armed: false,
            timer_key: None,
            timer_update: CursorTimerUpdate::Unchanged,
        }
    }

    pub(crate) fn snapshot(&self) -> CursorThemeSnapshot {
        CursorThemeSnapshot::new(Arc::clone(&self.assets), self.size, self.started_at)
    }

    pub(crate) fn replace_config(&mut self, config: &sweets_config::CursorConfig) {
        let theme = resolved_theme(config);
        if self.theme == theme && self.size == config.size() {
            return;
        }
        self.theme = theme;
        self.size = config.size();
        self.generation = self.generation.wrapping_add(1).max(1);
        self.assets = Arc::new(HashMap::new());
        self.pending.clear();
        self.missing.clear();
        self.order.clear();
        self.cache_bytes = 0;
        self.started_at = Instant::now();
        self.cancel_timer();
    }

    pub(crate) fn cursor_changed(&mut self) {
        self.started_at = Instant::now();
        self.cancel_timer();
    }

    pub(crate) fn request(&mut self, icon: CursorIcon, scale: i32) {
        if !(1..=8).contains(&scale) {
            return;
        }
        self.request_one(CursorIcon::Default, scale);
        if icon != CursorIcon::Default {
            self.request_one(icon, scale);
        }
    }

    fn request_one(&mut self, icon: CursorIcon, scale: i32) {
        let key = CursorCacheKey {
            icon,
            scale,
            requested_size: None,
        };
        self.request_key(key);
    }

    fn request_key(&mut self, key: CursorCacheKey) {
        if self.assets.contains_key(&key)
            || self.pending.contains(&key)
            || self.missing.contains(&key)
        {
            self.touch(key);
            return;
        }
        if self
            .loader
            .request(self.generation, Arc::clone(&self.theme), self.size, key)
        {
            self.pending.insert(key);
        }
    }

    pub(crate) fn apply_result(&mut self, result: CursorLoadResult) -> bool {
        if result.generation != self.generation {
            return false;
        }
        self.pending.remove(&result.key);
        match result.outcome {
            CursorLoadOutcome::Loaded(asset) => {
                self.insert(result.key, Arc::new(asset));
                debug!(
                    icon = result.key.icon.name(),
                    scale = result.key.scale,
                    requested_size = result.key.requested_size,
                    theme = %self.theme,
                    "loaded themed cursor"
                );
            }
            CursorLoadOutcome::Missing => {
                self.missing.insert(result.key);
                debug!(
                    icon = result.key.icon.name(),
                    scale = result.key.scale,
                    requested_size = result.key.requested_size,
                    theme = %self.theme,
                    "cursor theme does not provide requested icon"
                );
            }
            CursorLoadOutcome::Rejected(reason) => {
                self.missing.insert(result.key);
                warn!(
                    icon = result.key.icon.name(),
                    scale = result.key.scale,
                    requested_size = result.key.requested_size,
                    theme = %self.theme,
                    %reason,
                    "rejected cursor theme asset; retaining fallback"
                );
            }
        }
        true
    }

    fn insert(&mut self, key: CursorCacheKey, asset: Arc<CursorAsset>) {
        while self.assets.len() == CACHE_ENTRY_LIMIT
            || self.cache_bytes.saturating_add(asset.bytes) > CACHE_BYTE_LIMIT
        {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(removed) = Arc::make_mut(&mut self.assets).remove(&oldest) {
                self.cache_bytes = self.cache_bytes.saturating_sub(removed.bytes);
            }
        }
        if asset.bytes > CACHE_BYTE_LIMIT {
            self.missing.insert(key);
            return;
        }
        if let Some(previous) = Arc::make_mut(&mut self.assets).insert(key, asset.clone()) {
            self.cache_bytes = self.cache_bytes.saturating_sub(previous.bytes);
        }
        self.cache_bytes = self.cache_bytes.saturating_add(asset.bytes);
        self.touch(key);
    }

    fn touch(&mut self, key: CursorCacheKey) {
        if let Some(position) = self.order.iter().position(|cached| *cached == key) {
            self.order.remove(position);
        }
        if self.assets.contains_key(&key) {
            self.order.push_back(key);
        }
    }

    pub(crate) fn update_animation(&mut self, icon: Option<CursorIcon>, scale: Option<i32>) {
        let key = icon.zip(scale).map(|(icon, scale)| CursorCacheKey {
            icon,
            scale,
            requested_size: None,
        });
        let resolved = key.and_then(|key| {
            self.assets
                .get(&key)
                .cloned()
                .map(|asset| (key, asset))
                .or_else(|| {
                    let fallback = CursorCacheKey {
                        icon: CursorIcon::Default,
                        scale: key.scale,
                        requested_size: None,
                    };
                    self.assets
                        .get(&fallback)
                        .cloned()
                        .map(|asset| (fallback, asset))
                })
        });
        let animated = resolved.filter(|(_, asset)| asset.is_animated());
        if self.timer_armed
            && animated
                .as_ref()
                .is_some_and(|(key, _)| Some(*key) != self.timer_key)
        {
            self.cancel_timer();
        }
        match (animated, self.timer_armed) {
            (None, true) => self.cancel_timer(),
            (None, false) | (Some(_), true) => {}
            (Some((key, asset)), false) => {
                let (_, delay) = asset.frame(self.started_at.elapsed());
                let Some(delay) = delay else {
                    return;
                };
                self.timer_revision = self.timer_revision.wrapping_add(1).max(1);
                self.timer_armed = true;
                self.timer_key = Some(key);
                self.timer_update = CursorTimerUpdate::Schedule {
                    revision: self.timer_revision,
                    delay,
                };
            }
        }
    }

    pub(crate) fn handle_timer(&mut self, revision: u64) -> bool {
        if !self.timer_armed || revision != self.timer_revision {
            return false;
        }
        self.timer_armed = false;
        self.timer_key = None;
        true
    }

    pub(crate) fn take_timer_update(&mut self) -> CursorTimerUpdate {
        std::mem::replace(&mut self.timer_update, CursorTimerUpdate::Unchanged)
    }

    fn cancel_timer(&mut self) {
        if self.timer_armed {
            self.timer_revision = self.timer_revision.wrapping_add(1).max(1);
            self.timer_armed = false;
            self.timer_key = None;
            self.timer_update = CursorTimerUpdate::Cancel;
        }
    }
}

fn resolved_theme(config: &sweets_config::CursorConfig) -> Arc<str> {
    config
        .theme()
        .map(Arc::from)
        .or_else(|| {
            std::env::var("XCURSOR_THEME")
                .ok()
                .filter(|theme| {
                    !theme.is_empty()
                        && theme.len() <= 128
                        && theme != "."
                        && theme != ".."
                        && !theme.chars().any(|character| {
                            character.is_control() || matches!(character, '/' | '\\')
                        })
                })
                .map(Arc::from)
        })
        .unwrap_or_else(|| Arc::from("default"))
}
