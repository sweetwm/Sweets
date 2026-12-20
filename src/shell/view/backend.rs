use smithay::xwayland::X11Surface;
use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Rectangle},
    wayland::shell::xdg::ToplevelSurface,
};

use crate::layout::LayoutRect;
use crate::shell::x11::X11CoordinateSpace;

use super::{CommitEvidence, ConfigureEmission, x11::X11View, xdg::XdgView};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ViewKind {
    Xdg,
    X11,
}

impl ViewKind {
    pub(in crate::shell) fn label(self) -> &'static str {
        match self {
            Self::Xdg => "xdg",
            Self::X11 => "x11",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) struct ViewConfiguration {
    pub(in crate::shell) target: Option<LayoutRect>,
    pub(in crate::shell) active: bool,
    pub(in crate::shell) maximized: bool,
    pub(in crate::shell) fullscreen: bool,
    pub(in crate::shell) resizing: bool,
    pub(in crate::shell) minimized: bool,
    pub(in crate::shell) stacking: crate::desktop::StackingClass,
    pub(in crate::shell) urgent: bool,
}

pub(in crate::shell) struct ViewMetadata {
    pub(in crate::shell) title: Option<String>,
    pub(in crate::shell) app_id: Option<String>,
    pub(in crate::shell) class: Option<String>,
    pub(in crate::shell) instance: Option<String>,
    pub(in crate::shell) icon: Option<super::icon::ViewIcon>,
}

impl ViewMetadata {
    pub(in crate::shell) fn application_id(&self) -> Option<&str> {
        self.app_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .or_else(|| self.class.as_deref().filter(|id| !id.is_empty()))
    }
}

pub(super) enum ViewBackend {
    Xdg(Box<XdgView>),
    X11(Box<X11View>),
}

impl ViewBackend {
    pub(super) fn set_x11_coordinates(&mut self, coordinates: X11CoordinateSpace) {
        if let Self::X11(view) = self {
            view.set_coordinates(coordinates);
        }
    }

    pub(super) fn kind(&self) -> ViewKind {
        match self {
            Self::Xdg(_) => ViewKind::Xdg,
            Self::X11(_) => ViewKind::X11,
        }
    }

    pub(super) fn refresh_icon(&mut self) {
        if let Self::Xdg(view) = self {
            view.refresh_icon();
        }
    }

    pub(super) fn windowed_fullscreen(&self) -> bool {
        match self {
            Self::Xdg(view) => view.windowed_fullscreen(),
            Self::X11(_) => false,
        }
    }

    /// X11 has no equivalent handshake worth the complexity, state only
    /// exists on the XDG backend and a refusal there is unrepresentable
    pub(super) fn set_windowed_fullscreen(&mut self, windowed: bool) -> bool {
        match self {
            Self::Xdg(view) => view.set_windowed_fullscreen(windowed),
            Self::X11(_) => false,
        }
    }

    pub(super) fn set_x11_icon(&mut self, icon: Option<super::icon::ViewIcon>) {
        if let Self::X11(view) = self {
            view.set_icon(icon);
        }
    }

    pub(super) fn x11_window_id(&self) -> Option<u32> {
        match self {
            Self::Xdg(_) => None,
            Self::X11(view) => Some(view.window_id()),
        }
    }

    pub(super) fn xdg_toplevel(&self) -> Option<&ToplevelSurface> {
        match self {
            Self::Xdg(view) => Some(view.surface()),
            Self::X11(_) => None,
        }
    }

    pub(super) fn x11_surface(&self) -> Option<X11Surface> {
        match self {
            Self::Xdg(_) => None,
            Self::X11(view) => Some(view.surface().clone()),
        }
    }

    pub(super) fn ensure_initial_configure(&mut self, configuration: ViewConfiguration) {
        match self {
            Self::Xdg(view) => view.ensure_initial_configure(configuration),
            Self::X11(view) => view.ensure_initial_configure(configuration),
        }
    }

    pub(super) fn sync_configure(
        &mut self,
        configuration: ViewConfiguration,
        x11_protocol_target: Option<LayoutRect>,
    ) -> Option<ConfigureEmission> {
        match self {
            Self::Xdg(view) => view
                .sync_configure(configuration)
                .map(|serial| ConfigureEmission::Xdg { serial }),
            Self::X11(view) => view.sync_configure(configuration, x11_protocol_target),
        }
    }

    pub(super) fn flush_deferred_x11_configure(&mut self) -> Option<ConfigureEmission> {
        match self {
            Self::Xdg(_) => None,
            Self::X11(view) => view.flush_deferred_configure(),
        }
    }

    pub(super) fn configured_content_size(&self) -> Option<(i32, i32)> {
        match self {
            Self::Xdg(view) => view.configured_content_size(),
            Self::X11(view) => view.configured_content_size(),
        }
    }

    pub(super) fn send_configure(&self) {
        match self {
            Self::Xdg(view) => view.send_configure(),
            Self::X11(view) => view.send_configure(),
        }
    }

    pub(super) fn resend_configure(&self) -> Option<ConfigureEmission> {
        match self {
            Self::Xdg(view) => view
                .resend_configure()
                .map(|serial| ConfigureEmission::Xdg { serial }),
            Self::X11(view) => view.resend_configure(),
        }
    }

    pub(super) fn send_close(&self) {
        match self {
            Self::Xdg(view) => view.send_close(),
            Self::X11(view) => view.send_close(),
        }
    }

    pub(super) fn metadata(&self) -> ViewMetadata {
        match self {
            Self::Xdg(view) => view.metadata(),
            Self::X11(view) => view.metadata(),
        }
    }

    pub(super) fn parent_surface(&self) -> Option<WlSurface> {
        match self {
            Self::Xdg(view) => view.parent_surface(),
            Self::X11(_) => None,
        }
    }

    pub(super) fn opening_identity(&self) -> Option<sweets_config::ViewIdentity> {
        match self {
            Self::Xdg(view) => Some(view.opening_identity()),
            Self::X11(_) => None,
        }
    }

    pub(super) fn opening_size_hints(&self) -> crate::desktop::WindowSizeHints {
        match self {
            Self::Xdg(view) => view.opening_size_hints(),
            Self::X11(_) => crate::desktop::WindowSizeHints::default(),
        }
    }

    pub(super) fn set_decoration_preference(
        &self,
        preference: sweets_config::DecorationPreference,
        configure: bool,
    ) {
        match self {
            Self::Xdg(view) => view.set_decoration_preference(preference, configure),
            Self::X11(_) => {}
        }
    }

    pub(super) fn apply_opening_decoration(&self, preference: sweets_config::DecorationPreference) {
        if let Self::Xdg(view) = self {
            view.apply_opening_decoration(preference);
        }
    }

    pub(super) fn committed_window_geometry(
        &self,
        root_surface: &WlSurface,
    ) -> Rectangle<i32, Logical> {
        match self {
            Self::Xdg(view) => view.committed_window_geometry(),
            Self::X11(view) => view.committed_window_geometry(root_surface),
        }
    }

    pub(super) fn pending_window_size(&self, root_surface: &WlSurface) -> Option<(i32, i32)> {
        match self {
            Self::Xdg(view) => view.pending_window_size(),
            Self::X11(view) => view.pending_window_size(root_surface),
        }
    }

    pub(super) fn applied_commit_evidence(
        &self,
        content_size: Option<(i32, i32)>,
    ) -> Option<CommitEvidence> {
        match self {
            Self::Xdg(view) => {
                view.applied_acked_serial()
                    .map(|acknowledged| CommitEvidence::Xdg {
                        acknowledged,
                        content_size,
                    })
            }
            Self::X11(view) => Some(CommitEvidence::X11 {
                commit_epoch: view.applied_commit_epoch(),
                content_size,
            }),
        }
    }

    pub(super) fn pending_commit_evidence(
        &self,
        content_size: Option<(i32, i32)>,
    ) -> Option<CommitEvidence> {
        match self {
            Self::Xdg(view) => {
                view.pending_acked_serial()
                    .map(|acknowledged| CommitEvidence::Xdg {
                        acknowledged,
                        content_size,
                    })
            }
            Self::X11(view) => Some(CommitEvidence::X11 {
                commit_epoch: view.next_commit_epoch(),
                content_size,
            }),
        }
    }

    pub(super) fn committed(&mut self) {
        if let Self::X11(view) = self {
            view.committed();
        }
    }
}
