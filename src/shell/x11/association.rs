use std::time::Instant;

use smithay::xwayland::X11Surface;

use super::{LEGACY_ASSOCIATION_ATTEMPTS, LEGACY_ASSOCIATION_DEADLINE};
use crate::shell::ShellState;

impl ShellState {
    pub(crate) fn pending_legacy_x11(&mut self, now: Instant) -> Vec<(X11Surface, u32)> {
        let mut pending = self
            .pending_x11
            .iter_mut()
            .filter_map(|pending| {
                let started = pending.association_started?;
                #[expect(
                    deprecated,
                    reason = "bounded fallback for XWayland releases without serial association"
                )]
                let id = pending.surface.wl_surface_id()?;
                let allowed = pending.root.is_none()
                    && pending.association_attempts < LEGACY_ASSOCIATION_ATTEMPTS
                    && now.saturating_duration_since(started) <= LEGACY_ASSOCIATION_DEADLINE;
                if !allowed {
                    return None;
                }
                pending.association_attempts = pending.association_attempts.saturating_add(1);
                Some((pending.surface.clone(), id))
            })
            .collect::<Vec<_>>();
        pending.extend(self.pending_legacy_unmanaged_x11(now));
        pending
    }

    pub(crate) fn pending_legacy_x11_for_commit(
        &mut self,
        surface_id: u32,
        now: Instant,
    ) -> Vec<X11Surface> {
        let mut pending = self
            .pending_x11
            .iter_mut()
            .filter_map(|pending| {
                let started = pending.association_started?;
                #[expect(
                    deprecated,
                    reason = "bounded fallback for XWayland releases without serial association"
                )]
                let matches = pending.surface.wl_surface_id() == Some(surface_id);
                let allowed = pending.root.is_none()
                    && pending.association_attempts < LEGACY_ASSOCIATION_ATTEMPTS
                    && now.saturating_duration_since(started) <= LEGACY_ASSOCIATION_DEADLINE;
                if !matches || !allowed {
                    return None;
                }
                pending.association_attempts = pending.association_attempts.saturating_add(1);
                Some(pending.surface.clone())
            })
            .collect::<Vec<_>>();
        pending.extend(self.pending_legacy_unmanaged_x11_for_commit(surface_id, now));
        pending
    }

    pub(super) fn ensure_pending_x11(&mut self, surface: X11Surface) {
        if !self.has_x11_window(surface.window_id()) {
            self.add_x11_window(surface);
        }
    }

    pub(super) fn has_x11_window(&self, window: u32) -> bool {
        self.pending_x11
            .iter()
            .any(|pending| pending.surface.window_id() == window)
            || self
                .views
                .iter()
                .any(|view| view.x11_window_id() == Some(window))
    }
}
