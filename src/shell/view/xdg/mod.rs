use smithay::{
    reexports::{
        wayland_protocols::xdg::{
            decoration::zv1::server::zxdg_toplevel_decoration_v1, shell::server::xdg_toplevel,
        },
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    utils::{Logical, Rectangle, Serial, Size},
    wayland::{
        compositor::with_states,
        shell::xdg::{SurfaceCachedState, dialog::ToplevelDialogHint},
        shell::xdg::{ToplevelSurface, XdgToplevelSurfaceData},
    },
};
use tracing::trace;

use super::backend::{ViewConfiguration, ViewMetadata};
use super::icon::ToplevelIcon;

mod geometry;

use geometry::{pending_window_size, window_geometry};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct XdgConfiguration {
    size: Option<Size<i32, Logical>>,
    active: bool,
    maximized: bool,
    fullscreen: bool,
    resizing: bool,
}

impl From<ViewConfiguration> for XdgConfiguration {
    fn from(configuration: ViewConfiguration) -> Self {
        Self {
            size: protocol_size(configuration.target),
            active: configuration.active,
            maximized: configuration.maximized,
            fullscreen: configuration.fullscreen,
            resizing: configuration.resizing,
        }
    }
}

pub(super) struct XdgView {
    surface: ToplevelSurface,
    configured: Option<XdgConfiguration>,
    icon: ToplevelIcon,
}

impl XdgView {
    pub(super) fn new(surface: ToplevelSurface) -> Self {
        Self {
            surface,
            configured: None,
            icon: ToplevelIcon::default(),
        }
    }

    /// The icon protocol is double-buffered, so the committed value is only
    /// available once the client commits its root surface
    pub(super) fn refresh_icon(&mut self) {
        self.icon.refresh(self.surface.wl_surface());
    }

    pub(super) fn parent_for_surface(surface: &ToplevelSurface) -> Option<WlSurface> {
        surface.parent()
    }

    pub(super) fn parent_surface(&self) -> Option<WlSurface> {
        Self::parent_for_surface(&self.surface)
    }

    pub(super) fn ensure_initial_configure(&mut self, configuration: ViewConfiguration) {
        if self.surface.is_initial_configure_sent() {
            return;
        }
        let configuration = XdgConfiguration::from(configuration);
        self.apply_pending_state(configuration);
        let serial = self.surface.send_configure();
        trace!(
            surface = ?self.surface.wl_surface().id(),
            ?serial,
            size = ?configuration.size,
            "sent initial XDG toplevel configure"
        );
    }

    pub(super) fn sync_configure(&mut self, configuration: ViewConfiguration) -> Option<Serial> {
        let configuration = XdgConfiguration::from(configuration);
        if self.configured == Some(configuration) {
            return None;
        }

        self.apply_pending_state(configuration);
        self.surface
            .is_initial_configure_sent()
            .then(|| self.surface.send_pending_configure())
            .flatten()
    }

    /// Size carried by the last configure this view actually sent.
    ///
    /// The held presentation records what the user last saw, which is not the
    /// same thing: a superseded transaction can emit a configure whose round
    /// never reaches the renderer. Comparing this cached size against the next
    /// protocol target is the only way to notice that the client is living on
    /// an intermediate configure.
    pub(super) fn configured_content_size(&self) -> Option<(i32, i32)> {
        self.configured
            .and_then(|configuration| configuration.size)
            .map(|size| (size.w, size.h))
    }

    pub(super) fn send_configure(&self) {
        self.surface.send_configure();
    }

    pub(super) fn resend_configure(&self) -> Option<Serial> {
        self.surface
            .is_initial_configure_sent()
            .then(|| self.surface.send_configure())
    }

    pub(super) fn send_close(&self) {
        self.surface.send_close();
    }

    pub(super) fn metadata(&self) -> ViewMetadata {
        let (title, app_id) = with_states(self.surface.wl_surface(), |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .and_then(|attributes| attributes.lock().ok())
                .map_or((None, None), |attributes| {
                    (attributes.title.clone(), attributes.app_id.clone())
                })
        });
        ViewMetadata {
            title,
            app_id,
            class: None,
            instance: None,
            icon: self.icon.get().cloned(),
        }
    }

    pub(super) fn opening_identity(&self) -> sweets_config::ViewIdentity {
        with_states(self.surface.wl_surface(), |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .and_then(|attributes| attributes.lock().ok())
                .map(|attributes| {
                    let transient = attributes.parent.is_some();
                    let dialog = transient && attributes.dialog_hint != ToplevelDialogHint::Unknown;
                    sweets_config::ViewIdentity::xdg(
                        attributes.app_id.clone(),
                        attributes.title.clone(),
                        dialog,
                        transient,
                    )
                })
                .unwrap_or_else(|| sweets_config::ViewIdentity::xdg(None, None, false, false))
        })
    }

    pub(super) fn opening_size_hints(&self) -> crate::desktop::WindowSizeHints {
        with_states(self.surface.wl_surface(), |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let current = cached.current();
            crate::desktop::WindowSizeHints {
                minimum: (current.min_size.w > 0 || current.min_size.h > 0)
                    .then_some((current.min_size.w, current.min_size.h)),
                maximum: (current.max_size.w > 0 || current.max_size.h > 0)
                    .then_some((current.max_size.w, current.max_size.h)),
                ..Default::default()
            }
        })
    }

    pub(super) fn set_server_side_decoration(&self, configure: bool) {
        self.surface.with_pending_state(|state| {
            state.decoration_mode = Some(zxdg_toplevel_decoration_v1::Mode::ServerSide);
        });
        if configure && self.surface.is_initial_configure_sent() {
            self.surface.send_pending_configure();
        }
    }

    pub(super) fn committed_window_geometry(&self) -> Rectangle<i32, Logical> {
        window_geometry(self.surface.wl_surface())
    }

    pub(super) fn pending_window_size(&self) -> Option<(i32, i32)> {
        pending_window_size(self.surface.wl_surface())
    }

    pub(super) fn last_acked_serial(&self) -> Option<Serial> {
        with_states(self.surface.wl_surface(), |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()?
                .lock()
                .ok()?
                .last_acked
                .as_ref()
                .map(|configure| configure.serial)
        })
    }

    fn apply_pending_state(&mut self, configuration: XdgConfiguration) {
        self.surface.with_pending_state(|state| {
            state.size = configuration.size;
            state.bounds = configuration.size;
            state.fullscreen_output = None;
            set_state(
                &mut state.states,
                xdg_toplevel::State::Maximized,
                configuration.maximized,
            );
            set_state(
                &mut state.states,
                xdg_toplevel::State::Fullscreen,
                configuration.fullscreen,
            );
            let tiled = managed_tiled_edges(configuration);
            set_state(&mut state.states, xdg_toplevel::State::TiledTop, tiled);
            set_state(&mut state.states, xdg_toplevel::State::TiledBottom, tiled);
            set_state(&mut state.states, xdg_toplevel::State::TiledLeft, tiled);
            set_state(&mut state.states, xdg_toplevel::State::TiledRight, tiled);
            set_state(
                &mut state.states,
                xdg_toplevel::State::Resizing,
                configuration.resizing,
            );
            set_state(
                &mut state.states,
                xdg_toplevel::State::Activated,
                configuration.active,
            );
        });
        self.configured = Some(configuration);
    }
}

fn managed_tiled_edges(configuration: XdgConfiguration) -> bool {
    !configuration.fullscreen && !configuration.maximized
}

fn set_state(
    states: &mut smithay::wayland::shell::xdg::ToplevelStateSet,
    state: xdg_toplevel::State,
    enabled: bool,
) {
    if enabled {
        states.set(state);
    } else {
        states.unset(state);
    }
}

fn protocol_size(target: Option<crate::layout::LayoutRect>) -> Option<Size<i32, Logical>> {
    target
        .filter(|target| target.size.0 > 0 && target.size.1 > 0)
        .map(|target| target.size.into())
}

#[cfg(test)]
mod tests {
    use crate::layout::LayoutRect;

    use super::{ViewConfiguration, XdgConfiguration, managed_tiled_edges};

    #[test]
    fn xdg_configure_payload_ignores_position_but_tracks_size_and_state() {
        let base = ViewConfiguration {
            target: Some(LayoutRect::new((0, 0), (800, 600))),
            active: false,
            maximized: false,
            fullscreen: false,
            resizing: false,
            minimized: false,
            stacking: crate::desktop::StackingClass::Normal,
            urgent: false,
        };
        let moved = ViewConfiguration {
            target: Some(LayoutRect::new((2_000, 100), (800, 600))),
            ..base
        };
        let activated = ViewConfiguration {
            active: true,
            ..moved
        };
        let resized = ViewConfiguration {
            target: Some(LayoutRect::new((2_000, 100), (900, 600))),
            ..moved
        };

        assert_eq!(XdgConfiguration::from(base), XdgConfiguration::from(moved));
        assert_ne!(
            XdgConfiguration::from(moved),
            XdgConfiguration::from(activated)
        );
        assert_ne!(
            XdgConfiguration::from(moved),
            XdgConfiguration::from(resized)
        );
    }

    #[test]
    fn normal_managed_toplevels_always_advertise_tiled_edges() {
        let normal = XdgConfiguration::from(ViewConfiguration {
            target: Some(LayoutRect::new((0, 0), (800, 600))),
            active: false,
            maximized: false,
            fullscreen: false,
            resizing: false,
            minimized: false,
            stacking: crate::desktop::StackingClass::Normal,
            urgent: false,
        });

        assert!(managed_tiled_edges(normal));
        assert!(!managed_tiled_edges(XdgConfiguration {
            maximized: true,
            ..normal
        }));
        assert!(!managed_tiled_edges(XdgConfiguration {
            fullscreen: true,
            ..normal
        }));
    }
}
