//! `xdg-toplevel-icon-v1` state for one managed XDG toplevel

use smithay::{
    reexports::wayland_server::{
        Resource, backend::ObjectId, protocol::wl_buffer::WlBuffer, protocol::wl_surface::WlSurface,
    },
    wayland::{
        compositor::with_states, shm::with_buffer_contents,
        xdg_toplevel_icon::ToplevelIconCachedState,
    },
};
use tracing::debug;

const MAX_ICON_BUFFERS: usize = 16;

/// One managed toplevel's committed icon
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ViewIcon {
    name: Option<String>,
    buffers: Vec<ViewIconBuffer>,
}

impl ViewIcon {
    /// Themed icon name to resolve through the XDG icon theme specification
    pub(crate) fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub(crate) fn buffers(&self) -> &[ViewIconBuffer] {
        &self.buffers
    }
}

/// One square icon buffer the client declared
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ViewIconBuffer {
    size: i32,
    scale: i32,
}

impl ViewIconBuffer {
    /// Edge length of the square buffer in pixels
    pub(crate) const fn size(self) -> i32 {
        self.size
    }

    /// Buffer scale the client declared for that pixel data
    pub(crate) const fn scale(self) -> i32 {
        self.scale
    }
}

#[derive(Eq, PartialEq)]
struct IconSource {
    name: Option<String>,
    buffers: Vec<ObjectId>,
}

#[derive(Default)]
pub(in crate::shell) struct ToplevelIcon {
    source: Option<IconSource>,
    resolved: Option<ViewIcon>,
}

impl ToplevelIcon {
    /// Re-reads the committed icon, resolving buffer dimensions only when the
    /// client actually changed the icon
    pub(in crate::shell) fn refresh(&mut self, surface: &WlSurface) {
        let (source, buffers) = with_states(surface, |states| {
            let mut cached = states.cached_state.get::<ToplevelIconCachedState>();
            let current = cached.current();
            let name = current.icon_name().map(str::to_owned);
            let buffers = current.buffers().to_vec();
            let source = IconSource {
                name: name.clone(),
                buffers: buffers.iter().map(|(buffer, _)| buffer.id()).collect(),
            };
            (source, buffers)
        });

        if self.source.as_ref() == Some(&source) {
            return;
        }
        self.resolved = resolve(source.name.clone(), &buffers, surface);
        self.source = Some(source);
    }

    pub(in crate::shell) fn get(&self) -> Option<&ViewIcon> {
        self.resolved.as_ref()
    }
}

/// An icon carrying neither a name nor a usable buffer resets the window to its
/// default icon, which the protocol treats exactly like a null icon
fn resolve(
    name: Option<String>,
    buffers: &[(WlBuffer, i32)],
    surface: &WlSurface,
) -> Option<ViewIcon> {
    if buffers.len() > MAX_ICON_BUFFERS {
        debug!(
            surface = ?surface.id(),
            declared = buffers.len(),
            retained = MAX_ICON_BUFFERS,
            "bounded the toplevel icon buffers retained for one window"
        );
    }
    let buffers = buffers
        .iter()
        .take(MAX_ICON_BUFFERS)
        .filter_map(|(buffer, scale)| {
            // Smithay rejects a non-square or non-shm buffer at `add_buffer`,
            // so the committed width is the icon's edge length
            let size = with_buffer_contents(buffer, |_, _, data| data.width).ok()?;
            (size > 0 && *scale > 0).then_some(ViewIconBuffer {
                size,
                scale: *scale,
            })
        })
        .collect::<Vec<_>>();
    (name.is_some() || !buffers.is_empty()).then_some(ViewIcon { name, buffers })
}
