use std::time::{Duration, Instant};

use smithay::{
    reexports::wayland_server::{Weak, protocol::wl_surface::WlSurface},
    xwayland::X11Surface,
};
use tracing::debug;

use crate::shell::ShellState;

const LEGACY_ASSOCIATION_ATTEMPTS: u8 = 8;
const LEGACY_ASSOCIATION_DEADLINE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct LegacyAssociation {
    pub(super) started: Option<Instant>,
    pub(super) attempts: u8,
    pub(super) retired_root: Option<Weak<WlSurface>>,
}

impl LegacyAssociation {
    pub(super) fn candidate(
        &mut self,
        surface: &X11Surface,
        has_root: bool,
        now: Instant,
        committed_surface: Option<u32>,
    ) -> Option<(X11Surface, u32)> {
        let id = self.take_attempt(has_root, now, committed_surface, || {
            #[expect(
                deprecated,
                reason = "bounded fallback for XWayland without serial association"
            )]
            let id = surface.wl_surface_id();
            id
        })?;
        Some((surface.clone(), id))
    }

    fn take_attempt(
        &mut self,
        has_root: bool,
        now: Instant,
        committed_surface: Option<u32>,
        legacy_surface_id: impl FnOnce() -> Option<u32>,
    ) -> Option<u32> {
        let started = self.started?;
        if has_root
            || self.attempts >= LEGACY_ASSOCIATION_ATTEMPTS
            || now.saturating_duration_since(started) > LEGACY_ASSOCIATION_DEADLINE
        {
            return None;
        }
        let id = legacy_surface_id()?;
        if committed_surface.is_some_and(|committed| committed != id) {
            return None;
        }
        if self
            .retired_root
            .as_ref()
            .is_some_and(|root| root.id().protocol_id() == id && root.is_alive())
        {
            debug!(
                surface_id = id,
                "ignored the previous root of a remapped X11 window"
            );
            return None;
        }
        self.attempts += 1;
        Some(id)
    }
}

impl ShellState {
    pub(crate) fn pending_legacy_x11(&mut self, now: Instant) -> Vec<(X11Surface, u32)> {
        self.legacy_x11_candidates(now, None).collect()
    }

    pub(crate) fn pending_legacy_x11_for_commit(
        &mut self,
        surface_id: u32,
        now: Instant,
    ) -> Vec<X11Surface> {
        self.legacy_x11_candidates(now, Some(surface_id))
            .map(|(surface, _)| surface)
            .collect()
    }

    fn legacy_x11_candidates(
        &mut self,
        now: Instant,
        committed_surface: Option<u32>,
    ) -> impl Iterator<Item = (X11Surface, u32)> + '_ {
        self.pending_x11
            .iter_mut()
            .filter_map(move |pending| {
                pending.legacy_association.candidate(
                    &pending.surface,
                    pending.root.is_some(),
                    now,
                    committed_surface,
                )
            })
            .chain(self.unmanaged_x11.iter_mut().filter_map(move |window| {
                window.legacy_association_candidate(now, committed_surface)
            }))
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

#[cfg(test)]
mod tests {
    use std::{
        os::unix::net::UnixStream,
        sync::Arc,
        time::{Duration, Instant},
    };

    use smithay::reexports::wayland_server::{
        Client, DataInit, Dispatch, Display, DisplayHandle, Resource,
        protocol::wl_surface::{self, WlSurface},
    };

    use super::LegacyAssociation;

    struct TestDisplay;

    impl Dispatch<WlSurface, ()> for TestDisplay {
        fn request(
            _: &mut Self,
            _: &Client,
            _: &WlSurface,
            _: wl_surface::Request,
            _: &(),
            _: &DisplayHandle,
            _: &mut DataInit<'_, Self>,
        ) {
        }
    }

    #[test]
    fn both_selectors_enforce_the_same_deadline_and_attempt_limit() {
        let start = Instant::now();
        let deadline = start + Duration::from_secs(2);
        for commit in [None, Some(17)] {
            let mut retry = LegacyAssociation::default();
            assert_eq!(retry.take_attempt(false, start, commit, || Some(17)), None);

            retry.started = Some(start);
            let mut attempt = |has_root, at| retry.take_attempt(has_root, at, commit, || Some(17));
            assert_eq!(attempt(true, start), None);
            assert_eq!(attempt(false, deadline + Duration::from_nanos(1)), None);

            for _ in 0..8 {
                assert_eq!(attempt(false, deadline), Some(17));
            }
            assert_eq!(attempt(false, deadline), None);
        }
    }

    #[test]
    fn only_a_selected_legacy_id_spends_the_remaining_attempt() {
        let now = Instant::now();
        let mut retry = LegacyAssociation {
            started: Some(now),
            attempts: 7,
            ..LegacyAssociation::default()
        };

        assert_eq!(retry.take_attempt(false, now, None, || None), None);
        assert_eq!(retry.take_attempt(false, now, Some(18), || Some(17)), None);
        assert_eq!(
            retry.take_attempt(false, now, Some(17), || Some(17)),
            Some(17)
        );
        assert_eq!(retry.take_attempt(false, now, None, || Some(17)), None);
    }

    #[test]
    fn retired_surface_blocks_only_while_the_resource_is_alive() {
        let display = Display::<TestDisplay>::new().expect("private Wayland display");
        let mut handle = display.handle();
        let (connection, _peer) = UnixStream::pair().expect("socket pair");
        let client = handle
            .insert_client(connection, Arc::new(()))
            .expect("test client");
        let old_root = client
            .create_resource::<WlSurface, _, TestDisplay>(&handle, 1, ())
            .expect("retired surface");
        let id = old_root.id().protocol_id();
        let now = Instant::now();
        let mut retry = LegacyAssociation {
            started: Some(now),
            attempts: 7,
            retired_root: Some(old_root.downgrade()),
        };

        assert_eq!(retry.take_attempt(false, now, None, || Some(id)), None);
        assert_eq!(retry.take_attempt(false, now, Some(id), || Some(id)), None);
        handle
            .backend_handle()
            .destroy_object::<TestDisplay>(&old_root.id())
            .expect("destroy retired surface");
        assert_eq!(
            retry.take_attempt(false, now, Some(id), || Some(id)),
            Some(id)
        );
    }
}
