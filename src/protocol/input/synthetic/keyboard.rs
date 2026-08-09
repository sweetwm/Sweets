use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Seek},
    os::fd::OwnedFd,
    sync::{Arc, Mutex},
};

use smithay::{
    input::{Seat, keyboard::KeymapFile},
    reexports::{
        wayland_protocols_misc::zwp_virtual_keyboard_v1::server::{
            zwp_virtual_keyboard_manager_v1::{self, ZwpVirtualKeyboardManagerV1},
            zwp_virtual_keyboard_v1::{self, ZwpVirtualKeyboardV1},
        },
        wayland_server::{
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
            backend::{ClientId, GlobalId, ObjectId},
            protocol::wl_keyboard::{KeyState, KeymapFormat},
        },
    },
    utils::SERIAL_COUNTER,
};
use tracing::{debug, trace, warn};
use xkbcommon::xkb;

use super::{State, security, virtual_input::ResourceQuota};
use crate::input::InputOrigin;

const PROTOCOL_VERSION: u32 = 1;
const VIRTUAL_KEYBOARD_LIMIT: usize = 16;
const VIRTUAL_KEYMAP_BYTES_LIMIT: usize = 1_048_576;

pub(in crate::protocol) struct VirtualKeyboardState {
    _global: GlobalId,
    devices: ResourceQuota,
    next_keymap_id: u64,
    active_keymap_id: Option<u64>,
}

struct VirtualKeyboardGlobalData {
    filter: Box<dyn for<'client> Fn(&'client Client) -> bool + Send + Sync>,
}

#[derive(Debug)]
struct VirtualKeyboardUserData {
    seat: Seat<State>,
    keymap: Mutex<Option<Arc<VirtualKeymap>>>,
}

#[derive(Debug)]
struct VirtualKeymap {
    id: u64,
    file: KeymapFile,
    sent_to: Mutex<HashSet<ObjectId>>,
}

impl VirtualKeyboardState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        Self {
            _global: display.create_global::<State, ZwpVirtualKeyboardManagerV1, _>(
                PROTOCOL_VERSION,
                VirtualKeyboardGlobalData {
                    filter: Box::new(security::client_is_unrestricted),
                },
            ),
            devices: ResourceQuota::new(VIRTUAL_KEYBOARD_LIMIT),
            next_keymap_id: 1,
            active_keymap_id: None,
        }
    }

    fn reserve(&mut self) -> bool {
        self.devices.reserve()
    }

    fn release(&mut self) {
        self.devices.release();
    }

    fn install_keymap(&mut self, file: KeymapFile) -> Arc<VirtualKeymap> {
        let id = self.next_keymap_id;
        self.next_keymap_id = self.next_keymap_id.wrapping_add(1).max(1);
        Arc::new(VirtualKeymap {
            id,
            file,
            sent_to: Mutex::new(HashSet::new()),
        })
    }

    fn activate_keymap(&mut self, id: u64) -> bool {
        if self.active_keymap_id == Some(id) {
            return false;
        }
        self.active_keymap_id = Some(id);
        true
    }
}

impl GlobalDispatch<ZwpVirtualKeyboardManagerV1, VirtualKeyboardGlobalData> for State {
    fn bind(
        _state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ZwpVirtualKeyboardManagerV1>,
        _global_data: &VirtualKeyboardGlobalData,
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }

    fn can_view(client: Client, global_data: &VirtualKeyboardGlobalData) -> bool {
        (global_data.filter)(&client)
    }
}

impl Dispatch<ZwpVirtualKeyboardManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        manager: &ZwpVirtualKeyboardManagerV1,
        request: zwp_virtual_keyboard_manager_v1::Request,
        _data: &(),
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwp_virtual_keyboard_manager_v1::Request::CreateVirtualKeyboard { seat, id } => {
                if !state.virtual_keyboard.reserve() {
                    warn!("disconnecting a virtual-keyboard client that exceeded the device limit");
                    manager.post_error(
                        0_u32,
                        format!(
                            "Sweets permits at most {VIRTUAL_KEYBOARD_LIMIT} virtual keyboards"
                        ),
                    );
                    return;
                }
                let Some(seat) = Seat::<State>::from_resource(&seat) else {
                    state.virtual_keyboard.release();
                    manager.post_error(0_u32, "virtual keyboard references an unknown seat");
                    return;
                };
                data_init.init(
                    id,
                    VirtualKeyboardUserData {
                        seat,
                        keymap: Mutex::new(None),
                    },
                );
                debug!(
                    active = state.virtual_keyboard.devices.active(),
                    "created a trusted virtual keyboard"
                );
            }
            _ => unreachable!(),
        }
    }
}

impl Dispatch<ZwpVirtualKeyboardV1, VirtualKeyboardUserData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZwpVirtualKeyboardV1,
        request: zwp_virtual_keyboard_v1::Request,
        data: &VirtualKeyboardUserData,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwp_virtual_keyboard_v1::Request::Keymap { format, fd, size } => {
                match load_keymap(format, fd, size) {
                    Ok(keymap) => {
                        let keymap = state.virtual_keyboard.install_keymap(keymap);
                        *data
                            .keymap
                            .lock()
                            .expect("virtual keyboard keymap lock poisoned") = Some(keymap);
                    }
                    Err(message) => {
                        warn!(%message, "rejected a virtual-keyboard keymap");
                        resource.post_error(zwp_virtual_keyboard_v1::Error::NoKeymap, message);
                    }
                }
            }
            zwp_virtual_keyboard_v1::Request::Key {
                time,
                key,
                state: key_state,
            } => {
                if state.is_session_locked() {
                    trace!("suppressed virtual-keyboard input while the session is locked");
                    return;
                }
                let Some(keymap) = data
                    .keymap
                    .lock()
                    .expect("virtual keyboard keymap lock poisoned")
                    .clone()
                else {
                    resource.post_error(
                        zwp_virtual_keyboard_v1::Error::NoKeymap,
                        "`key` sent before keymap",
                    );
                    return;
                };
                state.notify_user_activity(InputOrigin::VirtualKeyboard);
                let keymap_changed = state.virtual_keyboard.activate_keymap(keymap.id);
                with_focused_keyboards(data, &keymap, keymap_changed, |keyboard| {
                    let key_state = if key_state == 1 {
                        KeyState::Pressed
                    } else {
                        KeyState::Released
                    };
                    keyboard.key(SERIAL_COUNTER.next_serial().into(), time, key, key_state);
                });
            }
            zwp_virtual_keyboard_v1::Request::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            } => {
                if state.is_session_locked() {
                    trace!("suppressed virtual-keyboard input while the session is locked");
                    return;
                }
                let Some(keymap) = data
                    .keymap
                    .lock()
                    .expect("virtual keyboard keymap lock poisoned")
                    .clone()
                else {
                    resource.post_error(
                        zwp_virtual_keyboard_v1::Error::NoKeymap,
                        "`modifiers` sent before keymap",
                    );
                    return;
                };
                let keymap_changed = state.virtual_keyboard.activate_keymap(keymap.id);
                with_focused_keyboards(data, &keymap, keymap_changed, |keyboard| {
                    keyboard.modifiers(
                        SERIAL_COUNTER.next_serial().into(),
                        mods_depressed,
                        mods_latched,
                        mods_locked,
                        group,
                    );
                });
            }
            zwp_virtual_keyboard_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        _resource: &ZwpVirtualKeyboardV1,
        _data: &VirtualKeyboardUserData,
    ) {
        state.virtual_keyboard.release();
        debug!(
            active = state.virtual_keyboard.devices.active(),
            "removed a trusted virtual keyboard"
        );
    }
}

fn load_keymap(format: u32, fd: OwnedFd, size: u32) -> Result<KeymapFile, String> {
    if format != KeymapFormat::XkbV1 as u32 {
        return Err(format!(
            "unsupported virtual-keyboard keymap format {format}"
        ));
    }
    let size = usize::try_from(size)
        .ok()
        .filter(|size| (1..=VIRTUAL_KEYMAP_BYTES_LIMIT).contains(size))
        .ok_or_else(|| {
            format!("virtual keyboard keymap exceeds {VIRTUAL_KEYMAP_BYTES_LIMIT} bytes")
        })?;
    let mut file = File::from(fd);
    let metadata = file
        .metadata()
        .map_err(|error| format!("could not inspect virtual keyboard keymap: {error}"))?;
    if !metadata.is_file() || metadata.len() < size as u64 {
        return Err("virtual keyboard keymap must be a complete regular file".to_owned());
    }
    file.rewind()
        .map_err(|error| format!("could not rewind virtual keyboard keymap: {error}"))?;
    let mut bytes = vec![0_u8; size];
    file.read_exact(&mut bytes)
        .map_err(|error| format!("could not read virtual keyboard keymap: {error}"))?;
    if bytes.last() == Some(&0) {
        bytes.pop();
    }
    if bytes.contains(&0) {
        return Err("virtual keyboard keymap contains an interior NUL byte".to_owned());
    }
    let source = String::from_utf8(bytes)
        .map_err(|_| "virtual keyboard keymap is not valid UTF-8".to_owned())?;
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_string(
        &context,
        source,
        xkb::KEYMAP_FORMAT_TEXT_V1,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .ok_or_else(|| "virtual keyboard keymap is not valid XKB".to_owned())?;
    Ok(KeymapFile::new(&keymap))
}

fn with_focused_keyboards(
    data: &VirtualKeyboardUserData,
    keymap: &VirtualKeymap,
    keymap_changed: bool,
    mut callback: impl FnMut(smithay::reexports::wayland_server::protocol::wl_keyboard::WlKeyboard),
) {
    let Some(handle) = data.seat.get_keyboard() else {
        return;
    };
    let Some(client) = handle
        .current_focus()
        .and_then(|focus| focus.wl_surface_owned())
        .and_then(|surface| surface.client())
    else {
        return;
    };
    for keyboard in handle.client_keyboards(&client) {
        let already_sent = keymap
            .sent_to
            .lock()
            .expect("virtual keymap recipient lock poisoned")
            .contains(&keyboard.id());
        if (keymap_changed || !already_sent)
            && let Err(error) = keymap.file.send(&keyboard)
        {
            warn!(%error, "could not send a virtual keymap to the focused client");
            continue;
        }
        if !already_sent {
            keymap
                .sent_to
                .lock()
                .expect("virtual keymap recipient lock poisoned")
                .insert(keyboard.id());
        }
        callback(keyboard);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use rustix::fs::MemfdFlags;

    use super::{KeymapFormat, VIRTUAL_KEYMAP_BYTES_LIMIT, load_keymap};

    fn keymap_fd(bytes: &[u8]) -> std::os::fd::OwnedFd {
        let fd = rustix::fs::memfd_create(c"sweets-test-keymap", MemfdFlags::CLOEXEC)
            .expect("create keymap memfd");
        let mut file = std::fs::File::from(fd);
        file.write_all(bytes).expect("write keymap memfd");
        file.into()
    }

    #[test]
    fn virtual_keymap_loader_accepts_a_bounded_compiled_keymap() {
        let context = xkbcommon::xkb::Context::new(xkbcommon::xkb::CONTEXT_NO_FLAGS);
        let keymap = xkbcommon::xkb::Keymap::new_from_names(
            &context,
            "",
            "",
            "",
            "",
            None,
            xkbcommon::xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("compile default keymap")
        .get_as_string(xkbcommon::xkb::KEYMAP_FORMAT_TEXT_V1);
        let size = u32::try_from(keymap.len()).expect("bounded test keymap");

        assert!(
            load_keymap(
                KeymapFormat::XkbV1 as u32,
                keymap_fd(keymap.as_bytes()),
                size
            )
            .is_ok()
        );
    }

    #[test]
    fn virtual_keymap_loader_rejects_oversized_and_non_regular_sources() {
        let oversized = u32::try_from(VIRTUAL_KEYMAP_BYTES_LIMIT + 1).expect("bounded limit");
        assert!(load_keymap(KeymapFormat::XkbV1 as u32, keymap_fd(&[]), oversized).is_err());

        let (read, write) = rustix::pipe::pipe().expect("create keymap pipe");
        drop(write);
        assert!(load_keymap(KeymapFormat::XkbV1 as u32, read, 1).is_err());
    }
}
