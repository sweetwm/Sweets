//! double-buffered per-toplevel icon state

use std::sync::Arc;

use smithay::{
    reexports::wayland_server::{DisplayHandle, protocol::wl_buffer::WlBuffer},
    wayland::compositor::{Cacheable, SurfaceData},
};

/// one buffer a client declared for an icon, with the square edge length and
/// scale that were validated when it was added
#[derive(Debug)]
pub(super) struct DeclaredBuffer {
    pub(super) buffer: WlBuffer,
    pub(super) scale: i32,
    pub(super) edge: i32,
}

#[derive(Debug, Default)]
pub(super) struct IconContent {
    pub(super) name: Option<String>,
    pub(super) buffers: Vec<DeclaredBuffer>,
}

impl IconContent {
    pub(super) fn is_empty(&self) -> bool {
        self.name.is_none() && self.buffers.is_empty()
    }
}

/// the icon assigned to one toplevel, `None` for the default icon
#[derive(Clone, Debug, Default)]
pub(super) struct ToplevelIconCachedState(pub(super) Option<Arc<IconContent>>);

impl Cacheable for ToplevelIconCachedState {
    fn commit(&mut self, _display: &DisplayHandle) -> Self {
        self.clone()
    }

    fn merge_into(self, into: &mut Self, _display: &DisplayHandle) {
        *into = self;
    }
}

/// one toplevel's committed icon, as the client declared it
pub(crate) struct CommittedToplevelIcon {
    pub(crate) name: Option<String>,
    pub(crate) buffers: Vec<(WlBuffer, i32)>,
}

/// reads the icon a toplevel's last commit applied
pub(crate) fn committed_toplevel_icon(states: &SurfaceData) -> CommittedToplevelIcon {
    let mut cached = states.cached_state.get::<ToplevelIconCachedState>();
    let Some(content) = cached.current().0.as_ref() else {
        return CommittedToplevelIcon {
            name: None,
            buffers: Vec::new(),
        };
    };
    CommittedToplevelIcon {
        name: content.name.clone(),
        buffers: content
            .buffers
            .iter()
            .map(|declared| (declared.buffer.clone(), declared.scale))
            .collect(),
    }
}
