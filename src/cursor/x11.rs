use std::time::Duration;

use smithay::input::pointer::CursorIcon;

use super::{CursorCacheKey, CursorThemeState, asset::CursorFrame};

impl CursorThemeState {
    pub(crate) fn x11_settings(&self) -> (&str, u16) {
        (&self.theme, self.size)
    }

    pub(crate) fn x11_default_frame(&self, client_scale: f64) -> Option<CursorFrame> {
        self.assets
            .get(&CursorCacheKey {
                icon: CursorIcon::Default,
                scale: 1,
                requested_size: Some(scaled_cursor_size(self.size, client_scale)),
            })
            .map(|asset| asset.frame(Duration::ZERO).0.clone())
    }

    pub(crate) fn request_x11_default(&mut self, client_scale: f64) {
        self.request_key(CursorCacheKey {
            icon: CursorIcon::Default,
            scale: 1,
            requested_size: Some(scaled_cursor_size(self.size, client_scale)),
        });
    }
}

fn scaled_cursor_size(logical_size: u16, client_scale: f64) -> u16 {
    (f64::from(logical_size) * client_scale)
        .round()
        .clamp(1.0, f64::from(u16::MAX)) as u16
}

#[cfg(test)]
mod tests {
    use super::scaled_cursor_size;

    #[test]
    fn x11_cursor_asset_uses_the_frozen_client_scale() {
        assert_eq!(scaled_cursor_size(24, 1.0), 24);
        assert_eq!(scaled_cursor_size(24, 1.5), 36);
        assert_eq!(scaled_cursor_size(24, 2.0), 48);
    }
}
