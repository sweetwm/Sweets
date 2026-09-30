use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Rectangle},
    xwayland::{X11Surface, xwm::X11SurfaceError},
};
use tracing::{debug, warn};

use crate::layout::LayoutRect;
use crate::shell::x11::X11CoordinateSpace;

use super::{
    ConfigureEmission,
    backend::{ViewConfiguration, ViewMetadata},
    geometry::{committed_surface_geometry, pending_surface_size},
};
use crate::shell::x11::properties::X11Metadata;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct X11Configuration {
    target: Option<LayoutRect>,
    active: bool,
    maximized: bool,
    fullscreen: bool,
    minimized: bool,
    stacking: crate::desktop::StackingClass,
    urgent: bool,
}

impl From<ViewConfiguration> for X11Configuration {
    fn from(value: ViewConfiguration) -> Self {
        Self {
            target: value.target,
            active: value.active,
            maximized: value.maximized,
            fullscreen: value.fullscreen,
            minimized: value.minimized,
            stacking: value.stacking,
            urgent: value.urgent,
        }
    }
}

pub(super) struct X11View {
    surface: X11Surface,
    coordinates: X11CoordinateSpace,
    desired: Option<X11Configuration>,
    configured_target: Option<Option<LayoutRect>>,
    configure_generation: u64,
    commit_epoch: u64,
    icon: Option<super::icon::ViewIcon>,
}

impl X11View {
    pub(super) fn new(surface: X11Surface, coordinates: X11CoordinateSpace) -> Self {
        // map admission already configured the X11 window before the Wayland root could
        // be published. Seed that protocol geometry so the first root commit is not
        // followed by a redundant configure and an impossible second-commit fence for
        // quiet clients such as xeyes.
        let configured = coordinates.to_sweets(surface.last_configure());
        let configured_target = (configured.size.w > 0 && configured.size.h > 0).then(|| {
            Some(LayoutRect::new(
                (configured.loc.x, configured.loc.y),
                (configured.size.w, configured.size.h),
            ))
        });
        Self {
            surface,
            coordinates,
            desired: None,
            configured_target,
            configure_generation: 0,
            commit_epoch: 0,
            icon: None,
        }
    }

    pub(super) fn set_coordinates(&mut self, coordinates: X11CoordinateSpace) {
        self.coordinates = coordinates;
        self.configured_target = None;
    }

    pub(super) fn window_id(&self) -> u32 {
        self.surface.window_id()
    }

    pub(super) fn surface(&self) -> &X11Surface {
        &self.surface
    }

    pub(super) fn ensure_initial_configure(&mut self, configuration: ViewConfiguration) {
        if self.desired.is_none() {
            let _ = self.sync_configure(configuration, None);
        }
    }

    pub(super) fn sync_configure(
        &mut self,
        configuration: ViewConfiguration,
        protocol_target: Option<LayoutRect>,
    ) -> Option<ConfigureEmission> {
        let next = X11Configuration::from(configuration);
        let protocol_target = protocol_target.or(next.target);
        if self.desired == Some(next) && self.configured_target == Some(protocol_target) {
            return None;
        }

        let geometry_changed = self.configured_target != Some(protocol_target);
        if geometry_changed {
            let rectangle = protocol_target.map(layout_rectangle);
            if let Err(error) =
                configure_x11_surface(&self.surface, protocol_target, self.coordinates)
            {
                warn!(
                    error = %error,
                    window = self.window_id(),
                    ?rectangle,
                    "failed to configure managed X11 window"
                );
                return None;
            }
            self.configure_generation = self.configure_generation.saturating_add(1);
        }
        if let Err(error) = self.surface.set_activated(next.active) {
            debug!(%error, window = self.window_id(), "failed to update X11 activation state");
        }
        if let Err(error) = self.surface.set_maximized(next.maximized) {
            debug!(%error, window = self.window_id(), "failed to update X11 maximized state");
        }
        if let Err(error) = self.surface.set_fullscreen(next.fullscreen) {
            debug!(%error, window = self.window_id(), "failed to update X11 fullscreen state");
        }
        if let Err(error) = self.surface.set_hidden(next.minimized) {
            debug!(%error, window = self.window_id(), "failed to update X11 minimized state");
        }
        if let Err(error) = self
            .surface
            .set_above(next.stacking == crate::desktop::StackingClass::Above)
        {
            debug!(%error, window = self.window_id(), "failed to update X11 above state");
        }
        if let Err(error) = self
            .surface
            .set_below(next.stacking == crate::desktop::StackingClass::Below)
        {
            debug!(%error, window = self.window_id(), "failed to update X11 below state");
        }
        if let Err(error) = self.surface.set_demands_attention(next.urgent) {
            debug!(%error, window = self.window_id(), "failed to update X11 attention state");
        }
        self.desired = Some(next);
        self.configured_target = Some(protocol_target);
        geometry_changed.then_some(ConfigureEmission::X11 {
            configure_generation: self.configure_generation,
            required_commit_epoch: self.next_commit_epoch(),
        })
    }

    pub(super) fn flush_deferred_configure(&mut self) -> Option<ConfigureEmission> {
        let target = self.desired?.target;
        if self.configured_target == Some(target) {
            return None;
        }
        let rectangle = target.map(layout_rectangle);
        if let Err(error) = configure_x11_surface(&self.surface, target, self.coordinates) {
            warn!(
                error = %error,
                window = self.window_id(),
                ?rectangle,
                "failed to flush deferred managed X11 geometry"
            );
            return None;
        }
        self.configured_target = Some(target);
        self.configure_generation = self.configure_generation.saturating_add(1);
        Some(ConfigureEmission::X11 {
            configure_generation: self.configure_generation,
            required_commit_epoch: self.next_commit_epoch(),
        })
    }

    /// size carried by the last geometry configure this view actually sent.
    /// the held presentation cannot answer this question: a superseded
    /// transaction can emit a configure whose round never reaches the
    /// renderer.
    pub(super) fn configured_content_size(&self) -> Option<(i32, i32)> {
        self.configured_target.flatten().map(|target| target.size)
    }

    pub(super) fn send_configure(&self) {
        if let Err(error) = self.surface.configure(None) {
            debug!(%error, window = self.window_id(), "failed to send synthetic X11 configure");
        }
    }

    pub(super) fn resend_configure(&self) -> Option<ConfigureEmission> {
        self.send_configure();
        self.desired?.target.map(|_| ConfigureEmission::X11 {
            configure_generation: self.configure_generation,
            required_commit_epoch: self.next_commit_epoch(),
        })
    }

    pub(super) fn send_close(&self) {
        if let Err(error) = self.surface.close() {
            warn!(%error, window = self.window_id(), "failed to close managed X11 window");
        }
    }

    /// adopts the `_NET_WM_ICON` the compositor's X11 reader resolved
    pub(super) fn set_icon(&mut self, icon: Option<super::icon::ViewIcon>) {
        if self.icon != icon {
            self.icon = icon;
        }
    }

    pub(super) fn metadata(&self) -> ViewMetadata {
        let metadata = X11Metadata::capture(&self.surface);
        let app_id = metadata.class.clone().or_else(|| metadata.instance.clone());
        ViewMetadata {
            title: metadata.title,
            app_id,
            class: metadata.class,
            instance: metadata.instance,
            icon: self.icon.clone(),
        }
    }

    pub(super) fn committed_window_geometry(
        &self,
        root_surface: &WlSurface,
    ) -> Rectangle<i32, Logical> {
        let geometry = committed_surface_geometry(root_surface);
        if geometry.size.w > 0 && geometry.size.h > 0 {
            geometry
        } else {
            Rectangle::new((0, 0).into(), self.surface.geometry().size)
        }
    }

    pub(super) fn pending_window_size(&self, root_surface: &WlSurface) -> Option<(i32, i32)> {
        pending_surface_size(root_surface)
    }

    pub(super) fn committed(&mut self) {
        self.commit_epoch = self.commit_epoch.saturating_add(1);
    }

    pub(super) const fn applied_commit_epoch(&self) -> u64 {
        self.commit_epoch
    }

    pub(super) fn next_commit_epoch(&self) -> u64 {
        self.commit_epoch.saturating_add(1)
    }
}

fn layout_rectangle(target: LayoutRect) -> Rectangle<i32, Logical> {
    Rectangle::new(target.location.into(), target.size.into())
}

pub(in crate::shell) fn configure_x11_surface(
    surface: &X11Surface,
    target: Option<LayoutRect>,
    coordinates: X11CoordinateSpace,
) -> Result<(), X11SurfaceError> {
    surface.configure(target.map(|target| layout_rectangle(coordinates.to_x11(target))))
}

#[cfg(test)]
mod tests {
    use crate::layout::LayoutRect;

    use super::{ViewConfiguration, X11Configuration};

    #[test]
    fn x11_configure_payload_tracks_global_position_size_and_state() {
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

        assert_ne!(X11Configuration::from(base), X11Configuration::from(moved));
        assert_ne!(
            X11Configuration::from(moved),
            X11Configuration::from(activated)
        );
    }
}
