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
use sweets_config::DecorationPreference;
use tracing::trace;

use super::backend::{ViewConfiguration, ViewMetadata};
use super::icon::ToplevelIcon;

mod geometry;

use geometry::{pending_window_size, window_geometry};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FullscreenConfigure {
    None,
    Output,
    Windowed,
}

impl FullscreenConfigure {
    fn sent(self) -> bool {
        self != Self::None
    }

    fn covers_output(self) -> bool {
        self == Self::Output
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct XdgConfiguration {
    size: Option<Size<i32, Logical>>,
    active: bool,
    maximized: bool,
    fullscreen: FullscreenConfigure,
    resizing: bool,
}

pub(super) struct XdgView {
    surface: ToplevelSurface,
    configured: Option<XdgConfiguration>,
    suspended: bool,
    icon: ToplevelIcon,
    windowed_fullscreen: bool,
}

impl XdgView {
    pub(super) fn new(surface: ToplevelSurface) -> Self {
        Self {
            surface,
            configured: None,
            suspended: false,
            icon: ToplevelIcon::default(),
            windowed_fullscreen: false,
        }
    }

    pub(super) fn surface(&self) -> &ToplevelSurface {
        &self.surface
    }

    pub(super) fn windowed_fullscreen(&self) -> bool {
        self.windowed_fullscreen
    }

    pub(super) fn set_windowed_fullscreen(&mut self, windowed: bool) -> bool {
        let changed = self.windowed_fullscreen != windowed;
        self.windowed_fullscreen = windowed;
        changed
    }

    fn configuration(&self, configuration: ViewConfiguration) -> XdgConfiguration {
        xdg_configuration(
            self.windowed_fullscreen,
            configuration,
            self.configured.and_then(|configured| configured.size),
        )
    }

    /// the icon protocol is double-buffered, so the committed value is only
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
        let configuration = self.configuration(configuration);
        self.apply_pending_state(configuration);
        if self.suspended {
            self.set_pending_suspended(false);
        }
        let serial = self.surface.send_configure();
        trace!(
            surface = ?self.surface.wl_surface().id(),
            ?serial,
            size = ?configuration.size,
            "sent initial XDG toplevel configure"
        );
    }

    pub(super) fn set_suspended(&mut self, suspended: bool) {
        if self.suspended == suspended
            || !self.surface.is_initial_configure_sent()
            || self.surface.version() < 6
        {
            return;
        }
        self.set_pending_suspended(suspended);
        self.surface.send_pending_configure();
        tracing::debug!(surface = ?self.surface.wl_surface().id(), suspended, "changed XDG suspension");
    }

    fn set_pending_suspended(&mut self, suspended: bool) {
        self.suspended = suspended;
        self.surface.with_pending_state(|state| {
            set_state(&mut state.states, xdg_toplevel::State::Suspended, suspended);
        });
    }

    pub(super) fn sync_configure(&mut self, configuration: ViewConfiguration) -> Option<Serial> {
        let configuration = self.configuration(configuration);
        if self.configured == Some(configuration) {
            return None;
        }

        self.apply_pending_state(configuration);
        self.surface
            .is_initial_configure_sent()
            .then(|| self.surface.send_pending_configure())
            .flatten()
    }

    /// size carried by the last configure this view actually sent
    pub(super) fn configured_content_size(&self) -> Option<(i32, i32)> {
        self.configured
            .and_then(|configuration| configuration.size)
            .map(|size| (size.w, size.h))
    }

    pub(super) fn send_configure(&self) {
        let _ = self.resend_configure();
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
        .with_sandbox(crate::protocol::surface_sandbox_identity(
            self.surface.wl_surface(),
        ))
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

    pub(super) fn set_decoration_preference(
        &self,
        preference: DecorationPreference,
        configure: bool,
    ) {
        self.surface.with_pending_state(|state| {
            state.decoration_mode = Some(decoration_mode(preference));
        });
        if configure && self.surface.is_initial_configure_sent() {
            self.surface.send_pending_configure();
        }
    }

    pub(super) fn apply_opening_decoration(&self, preference: DecorationPreference) {
        self.surface.with_pending_state(|state| {
            if state.decoration_mode.is_some() {
                state.decoration_mode = Some(decoration_mode(preference));
            }
        });
    }

    pub(super) fn committed_window_geometry(&self) -> Rectangle<i32, Logical> {
        window_geometry(self.surface.wl_surface())
    }

    pub(super) fn pending_window_size(&self) -> Option<(i32, i32)> {
        pending_window_size(self.surface.wl_surface())
    }

    pub(super) fn applied_acked_serial(&self) -> Option<Serial> {
        self.surface
            .with_cached_state(|state| state.last_acked.as_ref().map(|configure| configure.serial))
    }

    pub(super) fn pending_acked_serial(&self) -> Option<Serial> {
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
                configuration.fullscreen.sent(),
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

fn decoration_mode(preference: DecorationPreference) -> zxdg_toplevel_decoration_v1::Mode {
    match preference {
        DecorationPreference::Server => zxdg_toplevel_decoration_v1::Mode::ServerSide,
        DecorationPreference::Client => zxdg_toplevel_decoration_v1::Mode::ClientSide,
    }
}

fn managed_tiled_edges(configuration: XdgConfiguration) -> bool {
    !configuration.fullscreen.covers_output() && !configuration.maximized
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

/// the desktop's own fullscreen state wins over the windowed one, so the two can
/// never be sent together whatever order the requests arrive in
fn xdg_configuration(
    windowed: bool,
    configuration: ViewConfiguration,
    configured_size: Option<Size<i32, Logical>>,
) -> XdgConfiguration {
    let fullscreen = if configuration.fullscreen {
        FullscreenConfigure::Output
    } else if windowed {
        FullscreenConfigure::Windowed
    } else {
        FullscreenConfigure::None
    };
    XdgConfiguration {
        // Losing a layout slot hides a window without releasing its size constraint.
        size: protocol_size(configuration.target).or(configured_size),
        active: configuration.active,
        maximized: configuration.maximized && !fullscreen.sent(),
        fullscreen,
        resizing: configuration.resizing,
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

    use super::{
        FullscreenConfigure, ViewConfiguration, XdgConfiguration, managed_tiled_edges,
        xdg_configuration,
    };

    fn base() -> ViewConfiguration {
        ViewConfiguration {
            target: Some(LayoutRect::new((0, 0), (800, 600))),
            active: false,
            maximized: false,
            fullscreen: false,
            resizing: false,
            minimized: false,
            stacking: crate::desktop::StackingClass::Normal,
            urgent: false,
        }
    }

    fn sent(windowed: bool, configuration: ViewConfiguration) -> XdgConfiguration {
        xdg_configuration(windowed, configuration, None)
    }

    #[test]
    fn xdg_configure_payload_ignores_position_but_tracks_size_and_state() {
        let base = base();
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

        assert_eq!(sent(false, base), sent(false, moved));
        assert_ne!(sent(false, moved), sent(false, activated));
        assert_ne!(sent(false, moved), sent(false, resized));
        assert_ne!(sent(false, moved), sent(true, moved));

        let hidden = ViewConfiguration {
            target: None,
            ..base
        };
        assert_eq!(
            xdg_configuration(false, hidden, Some((800, 600).into())),
            sent(false, base)
        );
        assert_eq!(sent(false, hidden).size, None);
    }

    #[test]
    fn normal_managed_toplevels_always_advertise_tiled_edges() {
        let normal = sent(false, base());

        assert!(managed_tiled_edges(normal));
        assert!(!managed_tiled_edges(XdgConfiguration {
            maximized: true,
            ..normal
        }));
        assert!(!managed_tiled_edges(XdgConfiguration {
            fullscreen: FullscreenConfigure::Output,
            ..normal
        }));
    }

    #[test]
    fn windowed_fullscreen_is_sent_without_covering_the_output() {
        let windowed = sent(true, base());
        assert_eq!(windowed.fullscreen, FullscreenConfigure::Windowed);
        assert!(windowed.fullscreen.sent());
        assert!(!windowed.fullscreen.covers_output());
        assert!(managed_tiled_edges(windowed));

        let maximized = sent(
            true,
            ViewConfiguration {
                maximized: true,
                ..base()
            },
        );
        assert!(!maximized.maximized);
        assert!(managed_tiled_edges(maximized));
    }

    #[test]
    fn real_fullscreen_wins_over_a_windowed_flag() {
        let configuration = ViewConfiguration {
            fullscreen: true,
            ..base()
        };
        let covering = sent(true, configuration);
        assert_eq!(covering.fullscreen, FullscreenConfigure::Output);
        assert!(covering.fullscreen.covers_output());
        assert!(!managed_tiled_edges(covering));
        assert_eq!(covering, sent(false, configuration));
    }
}
