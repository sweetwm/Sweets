use std::time::{Duration, Instant};

use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Rectangle},
    xwayland::X11Surface,
};
use tracing::{debug, info, warn};

use super::{ShellState, View, view::configure_x11_surface};

const LEGACY_ASSOCIATION_ATTEMPTS: u8 = 8;
const LEGACY_ASSOCIATION_DEADLINE: Duration = Duration::from_secs(2);
const MAX_OVERRIDE_REDIRECT_WINDOWS: usize = 256;

pub(super) struct PendingX11View {
    id: crate::desktop::ViewId,
    surface: X11Surface,
    root: Option<WlSurface>,
    map_requested: bool,
    association_started: Option<Instant>,
    association_attempts: u8,
}

impl ShellState {
    pub(crate) fn add_x11_window(&mut self, surface: X11Surface) {
        if self.has_x11_window(surface.window_id()) {
            return;
        }
        let Some(id) = self.desktop.create_view(false) else {
            warn!(
                window = surface.window_id(),
                "cannot allocate stable X11 view identifier"
            );
            return;
        };
        debug!(
            ?id,
            window = surface.window_id(),
            "recorded pending managed X11 window"
        );
        self.pending_x11.push(PendingX11View {
            id,
            surface,
            root: None,
            map_requested: false,
            association_started: None,
            association_attempts: 0,
        });
    }

    pub(crate) fn add_x11_override_redirect_window(&mut self, surface: X11Surface) {
        if self.override_redirect_x11.len() >= MAX_OVERRIDE_REDIRECT_WINDOWS {
            warn!(
                window = surface.window_id(),
                "discarded override-redirect X11 bookkeeping at safety limit"
            );
            return;
        }
        if !self
            .override_redirect_x11
            .iter()
            .any(|candidate| candidate.window_id() == surface.window_id())
        {
            self.override_redirect_x11.push(surface);
        }
    }

    pub(crate) fn associate_x11_surface(
        &mut self,
        surface: X11Surface,
        root: WlSurface,
    ) -> Option<WlSurface> {
        self.ensure_pending_x11(surface.clone());
        let pending = self
            .pending_x11
            .iter_mut()
            .find(|pending| pending.surface.window_id() == surface.window_id())?;
        pending.root = Some(root.clone());
        pending.association_attempts = 0;
        if pending.map_requested {
            self.publish_x11(surface.window_id())
        } else {
            None
        }
    }

    pub(crate) fn map_x11_window(&mut self, surface: X11Surface) -> Option<WlSurface> {
        self.ensure_pending_x11(surface.clone());
        let window = surface.window_id();
        let Some(index) = self
            .pending_x11
            .iter()
            .position(|pending| pending.surface.window_id() == window)
        else {
            return surface.wl_surface();
        };
        let id = self.pending_x11[index].id;
        if surface.is_fullscreen() {
            self.desktop.set_fullscreen(id, None, true);
        } else if surface.is_maximized() {
            self.desktop.set_maximized(id, true);
        }
        let target = self.desktop.initial_content_target(id);
        if let Some(target) = target {
            let rectangle =
                Rectangle::<i32, Logical>::new(target.location.into(), target.size.into());
            if let Err(error) = configure_x11_surface(&surface, Some(target)) {
                warn!(%error, window, ?rectangle, "denied X11 map because initial configure failed");
                return None;
            }
        }
        if let Err(error) = surface.set_mapped(true) {
            warn!(%error, window, "denied X11 map because reparented window could not be mapped");
            return None;
        }
        self.pending_x11[index].map_requested = true;
        self.pending_x11[index]
            .association_started
            .get_or_insert_with(Instant::now);
        self.publish_x11(window)
    }

    pub(crate) fn remove_x11_window(&mut self, window: u32) -> Option<WlSurface> {
        self.override_redirect_x11
            .retain(|surface| surface.window_id() != window);
        if let Some(index) = self
            .pending_x11
            .iter()
            .position(|pending| pending.surface.window_id() == window)
        {
            let pending = self.pending_x11.remove(index);
            self.desktop.remove_view(pending.id);
            return pending.root;
        }
        let index = self
            .views
            .iter()
            .position(|view| view.x11_window_id() == Some(window))?;
        let root = self.views[index].root_surface().clone();
        self.handle_close_destroy(&root);
        let view = self.views.remove(index);
        self.cancel_floating_resize(view.id());
        self.desktop.remove_view(view.id());
        self.forget_resize_view(view.id());
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        info!(view = ?view.id(), window, surface = ?root.id(), "removed managed X11 window");
        Some(root)
    }

    pub(crate) fn remove_pending_x11_surface(&mut self, root: &WlSurface) -> bool {
        let Some(index) = self
            .pending_x11
            .iter()
            .position(|pending| pending.root.as_ref() == Some(root))
        else {
            return false;
        };
        let pending = self.pending_x11.remove(index);
        self.desktop.remove_view(pending.id);
        true
    }

    pub(crate) fn clear_x11_windows(&mut self) -> Vec<WlSurface> {
        let windows = self
            .views
            .iter()
            .filter_map(View::x11_window_id)
            .collect::<Vec<_>>();
        let roots = windows
            .into_iter()
            .filter_map(|window| self.remove_x11_window(window))
            .collect();
        let pending = std::mem::take(&mut self.pending_x11);
        for view in pending {
            self.desktop.remove_view(view.id);
        }
        self.override_redirect_x11.clear();
        roots
    }

    pub(crate) fn x11_window_count(&self) -> usize {
        self.views
            .iter()
            .filter(|view| view.x11_window_id().is_some())
            .count()
            + self.pending_x11.len()
            + self.override_redirect_x11.len()
    }

    pub(crate) fn x11_surface_root(&self, window: u32) -> Option<WlSurface> {
        self.views
            .iter()
            .find(|view| view.x11_window_id() == Some(window))
            .map(|view| view.root_surface().clone())
            .or_else(|| {
                self.pending_x11
                    .iter()
                    .find(|pending| pending.surface.window_id() == window)
                    .and_then(|pending| pending.root.clone())
            })
    }

    pub(crate) fn configure_x11_request(
        &mut self,
        surface: &X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        width: Option<u32>,
        height: Option<u32>,
    ) {
        if let Some(id) = self
            .views
            .iter()
            .find(|view| view.x11_window_id() == Some(surface.window_id()))
            .map(View::id)
        {
            self.sync_toplevel_configure(id);
            return;
        }
        let current = surface.geometry();
        let size = (
            width
                .and_then(|value| i32::try_from(value).ok())
                .unwrap_or(current.size.w)
                .max(1),
            height
                .and_then(|value| i32::try_from(value).ok())
                .unwrap_or(current.size.h)
                .max(1),
        );
        let requested = Rectangle::<i32, Logical>::new(
            (x.unwrap_or(current.loc.x), y.unwrap_or(current.loc.y)).into(),
            size.into(),
        );
        let requested = crate::layout::LayoutRect::new(
            (requested.loc.x, requested.loc.y),
            (requested.size.w, requested.size.h),
        );
        if let Err(error) = configure_x11_surface(surface, Some(requested)) {
            debug!(%error, window = surface.window_id(), "failed to acknowledge unmapped X11 configure request");
        }
    }

    #[allow(
        deprecated,
        reason = "bounded fallback for XWayland releases without serial association"
    )]
    pub(crate) fn pending_legacy_x11(&mut self, now: Instant) -> Vec<(X11Surface, u32)> {
        self.pending_x11
            .iter_mut()
            .filter_map(|pending| {
                let started = pending.association_started?;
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
            .collect()
    }

    #[allow(
        deprecated,
        reason = "bounded fallback for XWayland releases without serial association"
    )]
    pub(crate) fn pending_legacy_x11_for_commit(
        &mut self,
        surface_id: u32,
        now: Instant,
    ) -> Vec<X11Surface> {
        self.pending_x11
            .iter_mut()
            .filter_map(|pending| {
                let started = pending.association_started?;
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
            .collect()
    }

    fn ensure_pending_x11(&mut self, surface: X11Surface) {
        if !self.has_x11_window(surface.window_id()) {
            self.add_x11_window(surface);
        }
    }

    fn has_x11_window(&self, window: u32) -> bool {
        self.pending_x11
            .iter()
            .any(|pending| pending.surface.window_id() == window)
            || self
                .views
                .iter()
                .any(|view| view.x11_window_id() == Some(window))
    }

    fn publish_x11(&mut self, window: u32) -> Option<WlSurface> {
        let index = self
            .pending_x11
            .iter()
            .position(|pending| pending.surface.window_id() == window && pending.root.is_some())?;
        let pending = self.pending_x11.remove(index);
        let root = pending.root?;
        let view = View::new_x11(pending.id, pending.surface.clone(), root.clone());
        info!(
            view = ?view.id(),
            window,
            surface = ?root.id(),
            title = %pending.surface.title(),
            class = %pending.surface.class(),
            instance = %pending.surface.instance(),
            pid = ?pending.surface.pid(),
            startup_id = ?pending.surface.startup_id(),
            "published complete managed X11 view"
        );
        self.views.push(view);
        Some(root)
    }
}
