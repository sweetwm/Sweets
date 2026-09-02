//! `xdg-toplevel-icon-v1` protocol dispatch

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use smithay::{
    reexports::{
        wayland_protocols::xdg::{
            shell::server::xdg_toplevel::XdgToplevel,
            toplevel_icon::v1::server::{
                xdg_toplevel_icon_manager_v1::{
                    Request as ManagerRequest, XdgToplevelIconManagerV1,
                },
                xdg_toplevel_icon_v1::{
                    Error as IconError, Request as IconRequest, XdgToplevelIconV1,
                },
            },
        },
        wayland_server::{
            Client, DataInit, DisplayHandle, New, Resource, backend::GlobalId,
            protocol::wl_buffer::WlBuffer,
        },
    },
    wayland::{
        Dispatch2, GlobalDispatch2,
        compositor::with_states,
        shm::{BufferAccessError, with_buffer_contents},
    },
};
use tracing::debug;

use super::cache::{DeclaredBuffer, IconContent, ToplevelIconCachedState};
use crate::protocol::State;

const MAX_DECLARED_BUFFERS: usize = 64;

/// Owns the `xdg_toplevel_icon_manager_v1` global.
#[derive(Debug)]
pub(in crate::protocol) struct ToplevelIconState {
    _global: GlobalId,
}

impl ToplevelIconState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        Self {
            _global: display
                .create_global::<State, XdgToplevelIconManagerV1, _>(1, ToplevelIconGlobalData),
        }
    }
}

#[derive(Debug)]
struct ToplevelIconGlobalData;

impl GlobalDispatch2<XdgToplevelIconManagerV1, State> for ToplevelIconGlobalData {
    fn bind(
        &self,
        _state: &mut State,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<XdgToplevelIconManagerV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        // Sweets has no icon size preference, so the sequence is empty. The
        // protocol still requires the terminating `done`
        data_init.init(resource, ToplevelIconManagerData).done();
    }
}

#[derive(Debug)]
struct ToplevelIconManagerData;

impl Dispatch2<XdgToplevelIconManagerV1, State> for ToplevelIconManagerData {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        _manager: &XdgToplevelIconManagerV1,
        request: ManagerRequest,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        match request {
            ManagerRequest::CreateIcon { id } => {
                data_init.init(id, ToplevelIconData::default());
            }
            ManagerRequest::SetIcon { toplevel, icon } => set_icon(state, &toplevel, icon.as_ref()),
            _ => {}
        }
    }
}

fn set_icon(state: &mut State, toplevel: &XdgToplevel, icon: Option<&XdgToplevelIconV1>) {
    let Some(surface) = state
        .xdg_shell
        .get_toplevel(toplevel)
        .map(|toplevel| toplevel.wl_surface().clone())
    else {
        return;
    };
    let content = icon
        .and_then(XdgToplevelIconV1::data::<ToplevelIconData>)
        .and_then(ToplevelIconData::assign);

    debug!(
        surface = ?surface.id(),
        named = content.as_ref().is_some_and(|content| content.name.is_some()),
        buffers = content.as_ref().map_or(0, |content| content.buffers.len()),
        "staged an XDG toplevel icon for the next commit"
    );
    with_states(&surface, |states| {
        states
            .cached_state
            .get::<ToplevelIconCachedState>()
            .pending()
            .0 = content;
    });
}

#[derive(Debug)]
enum IconStage {
    Draft(IconContent),
    Assigned(Arc<IconContent>),
}

impl Default for IconStage {
    fn default() -> Self {
        Self::Draft(IconContent::default())
    }
}

/// User data of one `xdg_toplevel_icon_v1`
#[derive(Debug, Default)]
struct ToplevelIconData(Mutex<IconStage>);

impl ToplevelIconData {
    fn stage(&self) -> MutexGuard<'_, IconStage> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn assign(&self) -> Option<Arc<IconContent>> {
        let mut stage = self.stage();
        if let IconStage::Draft(content) = &mut *stage {
            *stage = IconStage::Assigned(Arc::new(std::mem::take(content)));
        }
        let IconStage::Assigned(content) = &*stage else {
            return None;
        };
        (!content.is_empty()).then(|| Arc::clone(content))
    }

    fn edit(&self, icon: &XdgToplevelIconV1, change: impl FnOnce(&mut IconContent)) {
        let mut stage = self.stage();
        let IconStage::Draft(content) = &mut *stage else {
            icon.post_error(
                IconError::Immutable,
                "the icon was already assigned to a toplevel through set_icon",
            );
            return;
        };
        change(content);
    }
}

impl Dispatch2<XdgToplevelIconV1, State> for ToplevelIconData {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        icon: &XdgToplevelIconV1,
        request: IconRequest,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        match request {
            IconRequest::SetName { icon_name } => {
                self.edit(icon, |content| content.name = Some(icon_name));
            }
            IconRequest::AddBuffer { buffer, scale } => self.edit(icon, |content| {
                if let Some(edge) = validated_edge(icon, &buffer) {
                    add_buffer(
                        content,
                        icon,
                        DeclaredBuffer {
                            buffer,
                            scale,
                            edge,
                        },
                    );
                }
            }),
            _ => {}
        }
    }
}

fn validated_edge(icon: &XdgToplevelIconV1, buffer: &WlBuffer) -> Option<i32> {
    match with_buffer_contents(buffer, |_, _, data| (data.width, data.height)) {
        Ok((width, height)) if width == height && width > 0 => Some(width),
        Ok(_) => {
            icon.post_error(
                IconError::InvalidBuffer,
                "the wl_buffer must be a non-empty square",
            );
            None
        }
        // A pool the compositor may not read cannot supply an icon either
        Err(BufferAccessError::NotManaged | BufferAccessError::NotReadable) => {
            icon.post_error(
                IconError::InvalidBuffer,
                "the wl_buffer must be backed by readable wl_shm",
            );
            None
        }
        Err(BufferAccessError::BadMap | BufferAccessError::NotWritable) => None,
    }
}

fn add_buffer(content: &mut IconContent, icon: &XdgToplevelIconV1, declared: DeclaredBuffer) {
    if let Some(existing) = content
        .buffers
        .iter_mut()
        .find(|existing| existing.edge == declared.edge && existing.scale == declared.scale)
    {
        *existing = declared;
        return;
    }
    if content.buffers.len() >= MAX_DECLARED_BUFFERS {
        debug!(
            icon = ?icon.id(),
            edge = declared.edge,
            scale = declared.scale,
            limit = MAX_DECLARED_BUFFERS,
            "declined to record a toplevel icon buffer past the declared-buffer bound"
        );
        return;
    }
    content.buffers.push(declared);
}
