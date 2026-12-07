use std::time::Instant;

use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Rectangle},
    xwayland::{X11Surface, xwm::Reorder},
};
use tracing::{debug, info, warn};

use super::{LEGACY_ASSOCIATION_ATTEMPTS, LEGACY_ASSOCIATION_DEADLINE};
use crate::shell::ShellState;

mod reuse;
mod scene;
mod stack;
use reuse::hold_reused_transient_until_repositioned;
use stack::{reorder_notified, reorder_requested, requested_geometry};

pub(crate) const MAX_UNMANAGED_X11_WINDOWS: usize = 256;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct X11WindowId(u32);

impl X11WindowId {
    pub(crate) fn new(window: u32) -> Self {
        Self(window)
    }

    pub(crate) fn raw(self) -> u32 {
        self.0
    }
}

pub(crate) struct UnmanagedX11 {
    id: X11WindowId,
    surface: X11Surface,
    pub(crate) root: Option<WlSurface>,
    geometry: Rectangle<i32, Logical>,
    mapped: bool,
    mapped_once: bool,
    awaiting_reposition: bool,
    association_started: Option<Instant>,
    association_attempts: u8,
}

impl UnmanagedX11 {
    fn new(surface: X11Surface, coordinates: super::coordinates::X11CoordinateSpace) -> Self {
        Self {
            id: X11WindowId::new(surface.window_id()),
            root: surface.wl_surface(),
            // geometry() is surface-local, last_configure() carries the XWM
            // root position, including configures that arrived before map.
            geometry: coordinates.to_sweets(surface.last_configure()),
            surface,
            mapped: false,
            mapped_once: false,
            awaiting_reposition: false,
            association_started: None,
            association_attempts: 0,
        }
    }
}

impl ShellState {
    pub(in crate::shell) fn sync_unmanaged_x11_coordinates(
        &mut self,
        coordinates: super::coordinates::X11CoordinateSpace,
    ) {
        for window in &mut self.unmanaged_x11 {
            // override-redirect geometry is X11-client authoritative and Smithay
            // intentionally rejects compositor configures for it. Reinterpret the
            // retained XWM rectangle whenever the normalized root origin changes.
            window.geometry = coordinates.to_sweets(window.surface.last_configure());
        }
    }

    pub(crate) fn unmanaged_x11_surface_for_root(&self, root: &WlSurface) -> Option<X11Surface> {
        self.unmanaged_x11
            .iter()
            .find(|window| window.root.as_ref() == Some(root))
            .map(|window| window.surface.clone())
    }

    pub(crate) fn has_unmanaged_x11(&self, id: X11WindowId) -> bool {
        self.unmanaged_x11.iter().any(|window| window.id == id)
    }

    pub(crate) fn record_unmanaged_x11(&mut self, surface: X11Surface) {
        let id = X11WindowId::new(surface.window_id());
        if let Some(window) = self.unmanaged_x11.iter_mut().find(|window| window.id == id) {
            window.surface = surface;
            return;
        }
        if self.unmanaged_x11.len() >= MAX_UNMANAGED_X11_WINDOWS {
            warn!(
                window = id.raw(),
                "discarded unmanaged X11 window at safety limit"
            );
            return;
        }
        self.unmanaged_x11
            .insert(0, UnmanagedX11::new(surface, self.x11_coordinates));
        debug!(window = id.raw(), "recorded unmanaged X11 window");
    }

    pub(crate) fn associate_unmanaged_x11(
        &mut self,
        surface: X11Surface,
        root: WlSurface,
    ) -> Option<WlSurface> {
        self.record_unmanaged_x11(surface.clone());
        let window = self
            .unmanaged_x11
            .iter_mut()
            .find(|window| window.id.raw() == surface.window_id())?;
        window.surface = surface;
        window.root = Some(root.clone());
        window.association_attempts = 0;
        window.mapped.then_some(root)
    }

    pub(crate) fn map_unmanaged_x11(&mut self, surface: X11Surface) -> Option<WlSurface> {
        self.record_unmanaged_x11(surface.clone());
        let geometry = self.x11_coordinates.to_sweets(surface.last_configure());
        let parent_output = surface
            .is_transient_for()
            .and_then(|parent| self.x11_window_output_name(parent));
        let geometry_output = self
            .desktop
            .preferred_output_intersecting(scene::layout_rect(geometry));
        let window = self
            .unmanaged_x11
            .iter_mut()
            .find(|window| window.id.raw() == surface.window_id())?;
        window.surface = surface;
        window.geometry = geometry;
        window.awaiting_reposition = hold_reused_transient_until_repositioned(
            window.mapped_once,
            parent_output.as_deref(),
            geometry_output.as_deref(),
        );
        window.mapped = true;
        window.mapped_once = true;
        window.association_started.get_or_insert_with(Instant::now);
        info!(
            window = window.id.raw(),
            geometry = ?window.geometry,
            associated = window.root.is_some(),
            held_for_reposition = window.awaiting_reposition,
            "mapped unmanaged X11 window"
        );
        window.root.clone()
    }

    pub(crate) fn configure_unmanaged_x11_request(
        &mut self,
        surface: &X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        width: Option<u32>,
        height: Option<u32>,
        reorder: Option<Reorder>,
    ) {
        let (x, y) = match (x, y) {
            (None, None) => (None, None),
            (x, y) => {
                let current = self
                    .unmanaged_x11
                    .iter()
                    .find(|window| window.id.raw() == surface.window_id())
                    .map(|window| window.geometry.loc)
                    .unwrap_or_default();
                let offset = self.x11_coordinates.offset();
                let (x, y) = self.x11_coordinates.to_sweets_location(
                    x.unwrap_or(current.x.saturating_add(offset.0)),
                    y.unwrap_or(current.y.saturating_add(offset.1)),
                );
                (Some(x), Some(y))
            }
        };
        self.record_unmanaged_x11(surface.clone());
        let id = X11WindowId::new(surface.window_id());
        if let Some(window) = self.unmanaged_x11.iter_mut().find(|window| window.id == id) {
            let geometry = requested_geometry(window.geometry, x, y, width, height);
            if window.geometry != geometry {
                window.geometry = geometry;
                window.awaiting_reposition = false;
            }
        }
        if let Some(reorder) = reorder {
            reorder_requested(&mut self.unmanaged_x11, id, reorder);
        }
    }

    pub(crate) fn notify_unmanaged_x11_configure(
        &mut self,
        surface: X11Surface,
        geometry: Rectangle<i32, Logical>,
        above: Option<u32>,
        above_is_managed: bool,
    ) -> bool {
        self.record_unmanaged_x11(surface.clone());
        let id = X11WindowId::new(surface.window_id());
        let Some(window) = self.unmanaged_x11.iter_mut().find(|window| window.id == id) else {
            return false;
        };
        let changed = window.geometry != geometry;
        window.geometry = geometry;
        if changed {
            window.awaiting_reposition = false;
        }
        let reordered = reorder_notified(
            &mut self.unmanaged_x11,
            id,
            above.map(X11WindowId::new),
            above_is_managed,
        );
        changed || reordered
    }

    pub(crate) fn unmap_unmanaged_x11(&mut self, id: X11WindowId) -> Option<WlSurface> {
        let window = self
            .unmanaged_x11
            .iter_mut()
            .find(|window| window.id == id)?;
        let root = window.root.take();
        window.mapped = false;
        window.association_started = None;
        self.unmanaged_focus.retain(|focused| *focused != id);
        info!(window = id.raw(), "unmapped unmanaged X11 window");
        root
    }

    pub(crate) fn remove_unmanaged_x11(&mut self, id: X11WindowId) -> Option<WlSurface> {
        let index = self
            .unmanaged_x11
            .iter()
            .position(|window| window.id == id)?;
        let window = self.unmanaged_x11.remove(index);
        self.unmanaged_focus.retain(|focused| *focused != id);
        info!(window = id.raw(), "destroyed unmanaged X11 window");
        window.root
    }

    pub(crate) fn dissociate_unmanaged_x11(&mut self, root: &WlSurface) -> bool {
        let Some(window) = self
            .unmanaged_x11
            .iter_mut()
            .find(|window| window.root.as_ref() == Some(root))
        else {
            return false;
        };
        window.root = None;
        window.mapped = false;
        self.unmanaged_focus.retain(|focused| *focused != window.id);
        true
    }

    pub(crate) fn pending_legacy_unmanaged_x11(&mut self, now: Instant) -> Vec<(X11Surface, u32)> {
        self.unmanaged_x11
            .iter_mut()
            .filter_map(|window| {
                let started = window.association_started?;
                #[expect(
                    deprecated,
                    reason = "bounded fallback for XWayland releases without serial association"
                )]
                let id = window.surface.wl_surface_id()?;
                let allowed = window.root.is_none()
                    && window.association_attempts < LEGACY_ASSOCIATION_ATTEMPTS
                    && now.saturating_duration_since(started) <= LEGACY_ASSOCIATION_DEADLINE;
                if !allowed {
                    return None;
                }
                window.association_attempts = window.association_attempts.saturating_add(1);
                Some((window.surface.clone(), id))
            })
            .collect()
    }

    pub(crate) fn pending_legacy_unmanaged_x11_for_commit(
        &mut self,
        surface_id: u32,
        now: Instant,
    ) -> Vec<X11Surface> {
        self.unmanaged_x11
            .iter_mut()
            .filter_map(|window| {
                let started = window.association_started?;
                #[expect(
                    deprecated,
                    reason = "bounded fallback for XWayland releases without serial association"
                )]
                let matches = window.surface.wl_surface_id() == Some(surface_id);
                let allowed = window.root.is_none()
                    && window.association_attempts < LEGACY_ASSOCIATION_ATTEMPTS
                    && now.saturating_duration_since(started) <= LEGACY_ASSOCIATION_DEADLINE;
                if !matches || !allowed {
                    return None;
                }
                window.association_attempts = window.association_attempts.saturating_add(1);
                Some(window.surface.clone())
            })
            .collect()
    }
}
