use smithay::{
    utils::{Logical, Point, Rectangle},
    xwayland::X11Surface,
};
use tracing::{debug, warn};

use crate::layout::LayoutRect;

use super::{
    ConfigureEmission,
    backend::{ViewConfiguration, ViewMetadata},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct X11Configuration {
    target: Option<LayoutRect>,
    active: bool,
    maximized: bool,
    fullscreen: bool,
}

impl From<ViewConfiguration> for X11Configuration {
    fn from(value: ViewConfiguration) -> Self {
        Self {
            target: value.target,
            active: value.active,
            maximized: value.maximized,
            fullscreen: value.fullscreen,
        }
    }
}

pub(super) struct X11View {
    surface: X11Surface,
    configured: Option<X11Configuration>,
    configure_generation: u64,
    commit_epoch: u64,
}

impl X11View {
    pub(super) fn new(surface: X11Surface) -> Self {
        Self {
            surface,
            configured: None,
            configure_generation: 0,
            commit_epoch: 0,
        }
    }

    pub(super) fn window_id(&self) -> u32 {
        self.surface.window_id()
    }

    pub(super) fn ensure_initial_configure(&mut self, configuration: ViewConfiguration) {
        if self.configured.is_none() {
            let _ = self.sync_configure(configuration);
        }
    }

    pub(super) fn sync_configure(
        &mut self,
        configuration: ViewConfiguration,
    ) -> Option<ConfigureEmission> {
        let next = X11Configuration::from(configuration);
        if self.configured == Some(next) {
            return None;
        }

        let previous_target = self.configured.and_then(|configured| configured.target);
        let geometry_changed = previous_target != next.target;
        if geometry_changed {
            let rectangle = next.target.map(layout_rectangle);
            if let Err(error) = self.surface.configure(rectangle) {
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
        self.configured = Some(next);
        geometry_changed.then_some(ConfigureEmission::X11 {
            configure_generation: self.configure_generation,
            required_commit_epoch: self.next_commit_epoch(),
        })
    }

    pub(super) fn send_configure(&self) {
        if let Err(error) = self.surface.configure(None) {
            debug!(%error, window = self.window_id(), "failed to send synthetic X11 configure");
        }
    }

    pub(super) fn resend_configure(&self) -> Option<ConfigureEmission> {
        self.send_configure();
        self.configured?.target.map(|_| ConfigureEmission::X11 {
            configure_generation: self.configure_generation,
            required_commit_epoch: self.next_commit_epoch(),
        })
    }

    pub(super) fn send_close(&self) {
        if let Err(error) = self.surface.close() {
            warn!(%error, window = self.window_id(), "failed to close managed X11 window");
        }
    }

    pub(super) fn metadata(&self) -> ViewMetadata {
        let title = non_empty(self.surface.title());
        let app_id = non_empty(self.surface.class()).or_else(|| non_empty(self.surface.instance()));
        ViewMetadata { title, app_id }
    }

    pub(super) fn committed_window_geometry(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(Point::from((0, 0)), self.surface.geometry().size)
    }

    pub(super) fn pending_window_size(&self) -> Option<(i32, i32)> {
        let size = self.surface.geometry().size;
        (size.w > 0 && size.h > 0).then_some((size.w, size.h))
    }

    pub(super) fn committed(&mut self) {
        self.commit_epoch = self.commit_epoch.saturating_add(1);
    }

    pub(super) fn next_commit_epoch(&self) -> u64 {
        self.commit_epoch.saturating_add(1)
    }
}

fn layout_rectangle(target: LayoutRect) -> Rectangle<i32, Logical> {
    Rectangle::new(target.location.into(), target.size.into())
}

fn non_empty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

#[cfg(test)]
mod tests {
    use crate::layout::LayoutRect;

    use super::{ViewConfiguration, X11Configuration};

    #[test]
    fn x11_configure_payload_tracks_global_position_size_and_state() {
        let base = ViewConfiguration::new(
            Some(LayoutRect::new((0, 0), (800, 600))),
            false,
            true,
            false,
            false,
            false,
        );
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
