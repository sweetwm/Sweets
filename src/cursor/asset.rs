use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use smithay::{
    backend::renderer::element::memory::MemoryRenderBuffer,
    input::pointer::CursorIcon,
    utils::{Logical, Point},
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct CursorCacheKey {
    pub(crate) icon: CursorIcon,
    pub(crate) scale: i32,
    pub(crate) requested_size: Option<u16>,
}

#[derive(Clone)]
pub(crate) struct CursorFrame {
    pub(crate) buffer: MemoryRenderBuffer,
    pub(crate) hotspot: Point<f64, Logical>,
    pub(crate) x11_rgba: Arc<[u8]>,
    pub(crate) x11_size: (u16, u16),
    pub(crate) x11_hotspot: (u16, u16),
    pub(super) delay: Duration,
}

pub(crate) struct CursorAsset {
    pub(super) frames: Arc<[CursorFrame]>,
    pub(super) bytes: usize,
    pub(super) cycle: Duration,
}

impl CursorAsset {
    pub(crate) fn frame(&self, elapsed: Duration) -> (&CursorFrame, Option<Duration>) {
        if self.frames.len() == 1 || self.cycle.is_zero() {
            return (&self.frames[0], None);
        }
        let mut position = elapsed.as_millis() % self.cycle.as_millis();
        for frame in self.frames.iter() {
            let delay = frame.delay.as_millis();
            if position < delay {
                let remaining = u64::try_from(delay - position).unwrap_or(u64::MAX);
                return (frame, Some(Duration::from_millis(remaining.max(1))));
            }
            position -= delay;
        }
        (&self.frames[0], Some(self.frames[0].delay))
    }

    pub(super) fn is_animated(&self) -> bool {
        self.frames.len() > 1 && !self.cycle.is_zero()
    }
}

#[derive(Clone)]
pub(crate) struct CursorThemeSnapshot {
    assets: Arc<HashMap<CursorCacheKey, Arc<CursorAsset>>>,
    logical_size: u16,
    started_at: Instant,
}

impl CursorThemeSnapshot {
    pub(crate) fn empty() -> Self {
        Self {
            assets: Arc::new(HashMap::new()),
            logical_size: 0,
            started_at: Instant::now(),
        }
    }

    pub(super) fn new(
        assets: Arc<HashMap<CursorCacheKey, Arc<CursorAsset>>>,
        logical_size: u16,
        started_at: Instant,
    ) -> Self {
        Self {
            assets,
            logical_size,
            started_at,
        }
    }

    pub(crate) fn frame(
        &self,
        icon: CursorIcon,
        scale: i32,
    ) -> Option<(&CursorFrame, Option<Duration>)> {
        let key = CursorCacheKey {
            icon,
            scale,
            requested_size: None,
        };
        self.assets
            .get(&key)
            .or_else(|| {
                self.assets.get(&CursorCacheKey {
                    icon: CursorIcon::Default,
                    scale,
                    requested_size: None,
                })
            })
            .map(|asset| asset.frame(self.started_at.elapsed()))
    }

    pub(crate) fn x11_target_size(&self, client_scale: f64) -> Option<(u16, u16)> {
        (self.logical_size > 0).then(|| {
            let size = scaled_cursor_size(self.logical_size, client_scale);
            (size, size)
        })
    }
}

pub(super) fn scaled_cursor_size(logical_size: u16, client_scale: f64) -> u16 {
    (f64::from(logical_size) * client_scale)
        .round()
        .clamp(1.0, f64::from(u16::MAX)) as u16
}
