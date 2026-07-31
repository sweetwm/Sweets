use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Rectangle},
};

use crate::layout::LayoutRect;

use super::{CommitEvidence, ConfigureEmission, xdg::XdgView};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum ViewKind {
    Xdg,
}

impl ViewKind {
    pub(in crate::shell) fn label(self) -> &'static str {
        match self {
            Self::Xdg => "xdg",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ViewConfiguration {
    pub(super) target: Option<LayoutRect>,
    pub(super) active: bool,
    pub(super) tiled: bool,
    pub(super) maximized: bool,
    pub(super) fullscreen: bool,
    pub(super) resizing: bool,
}

impl ViewConfiguration {
    pub(super) fn new(
        target: Option<LayoutRect>,
        active: bool,
        tiled: bool,
        maximized: bool,
        fullscreen: bool,
        resizing: bool,
    ) -> Self {
        Self {
            target,
            active,
            tiled,
            maximized,
            fullscreen,
            resizing,
        }
    }
}

pub(super) struct ViewMetadata {
    pub(super) title: Option<String>,
    pub(super) app_id: Option<String>,
}

pub(super) enum ViewBackend {
    Xdg(XdgView),
}

impl ViewBackend {
    pub(super) fn kind(&self) -> ViewKind {
        match self {
            Self::Xdg(_) => ViewKind::Xdg,
        }
    }

    pub(super) fn ensure_initial_configure(&mut self, configuration: ViewConfiguration) {
        match self {
            Self::Xdg(view) => view.ensure_initial_configure(configuration),
        }
    }

    pub(super) fn sync_configure(
        &mut self,
        configuration: ViewConfiguration,
    ) -> Option<ConfigureEmission> {
        match self {
            Self::Xdg(view) => view
                .sync_configure(configuration)
                .map(|serial| ConfigureEmission::Xdg { serial }),
        }
    }

    pub(super) fn send_configure(&self) {
        match self {
            Self::Xdg(view) => view.send_configure(),
        }
    }

    pub(super) fn resend_configure(&self) -> Option<ConfigureEmission> {
        match self {
            Self::Xdg(view) => view
                .resend_configure()
                .map(|serial| ConfigureEmission::Xdg { serial }),
        }
    }

    pub(super) fn send_close(&self) {
        match self {
            Self::Xdg(view) => view.send_close(),
        }
    }

    pub(super) fn metadata(&self) -> ViewMetadata {
        match self {
            Self::Xdg(view) => view.metadata(),
        }
    }

    pub(super) fn parent_surface(&self) -> Option<WlSurface> {
        match self {
            Self::Xdg(view) => view.parent_surface(),
        }
    }

    pub(super) fn set_server_side_decoration(&self, configure: bool) {
        match self {
            Self::Xdg(view) => view.set_server_side_decoration(configure),
        }
    }

    pub(super) fn committed_window_geometry(&self) -> Rectangle<i32, Logical> {
        match self {
            Self::Xdg(view) => view.committed_window_geometry(),
        }
    }

    pub(super) fn pending_window_size(&self) -> Option<(i32, i32)> {
        match self {
            Self::Xdg(view) => view.pending_window_size(),
        }
    }

    pub(super) fn pending_commit_evidence(
        &self,
        content_size: Option<(i32, i32)>,
    ) -> Option<CommitEvidence> {
        match self {
            Self::Xdg(view) => view
                .last_acked_serial()
                .map(|acknowledged| CommitEvidence::Xdg {
                    acknowledged,
                    content_size,
                }),
        }
    }
}
