use std::{
    fs::File,
    io::{Read, Seek},
    os::fd::OwnedFd,
    sync::{Arc, Mutex},
};

use smithay::{
    backend::input::{KeyState as BackendKeyState, Keycode},
    input::{
        Seat,
        keyboard::{
            Error as KeyboardError, FilterResult, KeyboardSource, KeymapFile, ModifiersState,
        },
    },
    reexports::{
        wayland_protocols_misc::zwp_virtual_keyboard_v1::server::{
            zwp_virtual_keyboard_manager_v1::{self, ZwpVirtualKeyboardManagerV1},
            zwp_virtual_keyboard_v1::{self, ZwpVirtualKeyboardV1},
        },
        wayland_server::{
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
            backend::{ClientId, GlobalId},
            protocol::wl_keyboard::{KeyState as WlKeyState, KeymapFormat, WlKeyboard},
        },
    },
    utils::SERIAL_COUNTER,
};
use tracing::{debug, trace, warn};
use xkbcommon::xkb;

use super::{State, security, virtual_input::ResourceQuota};
use crate::{input::InputOrigin, protocol::unhandled};

const PROTOCOL_VERSION: u32 = 1;
const VIRTUAL_KEYBOARD_LIMIT: usize = 16;
const VIRTUAL_KEYMAP_BYTES_LIMIT: usize = 1_048_576;

pub(in crate::protocol) struct VirtualKeyboardState {
    _global: GlobalId,
    devices: ResourceQuota,
    next_keymap_id: u64,
    physical_keymap: Arc<KeymapFile>,
    activation: VirtualKeymapActivation,
}

struct VirtualKeyboardGlobalData {
    filter: Box<dyn for<'client> Fn(&'client Client) -> bool + Send + Sync>,
}

#[derive(Debug)]
struct VirtualKeyboardUserData {
    seat: Seat<State>,
    source: KeyboardSource,
    keymap: Mutex<Option<Arc<VirtualKeymap>>>,
}

#[derive(Debug)]
struct VirtualKeymap {
    id: u64,
    file: KeymapFile,
    modifiers: Mutex<VirtualModifiers>,
    sent_to: Mutex<Vec<WlKeyboard>>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct VirtualModifiers {
    depressed: u32,
    latched: u32,
    locked: u32,
    group: u32,
}

impl VirtualModifiers {
    fn from_physical(modifiers: ModifiersState) -> Self {
        let serialized = modifiers.serialized;
        Self {
            depressed: serialized.depressed,
            latched: serialized.latched,
            locked: serialized.locked,
            group: serialized.layout_effective,
        }
    }
}

#[derive(Debug)]
struct ActiveVirtualKeymap {
    owner: KeyboardSource,
    keymap: Arc<VirtualKeymap>,
}

#[derive(Debug, Default)]
struct VirtualKeymapActivation {
    active: Option<ActiveVirtualKeymap>,
}

impl VirtualKeymapActivation {
    fn is(&self, owner: KeyboardSource, keymap_id: u64) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.owner == owner && active.keymap.id == keymap_id)
    }

    fn activate(&mut self, owner: KeyboardSource, keymap: Arc<VirtualKeymap>) -> bool {
        if self.is(owner, keymap.id) {
            return false;
        }
        self.active = Some(ActiveVirtualKeymap { owner, keymap });
        true
    }

    fn take(&mut self) -> Option<ActiveVirtualKeymap> {
        self.active.take()
    }
}

impl VirtualKeyboardState {
    pub(in crate::protocol) fn new(
        display: &DisplayHandle,
        config: &sweets_config::KeyboardConfig,
    ) -> Result<Self, KeyboardError> {
        Ok(Self {
            _global: display.create_global::<State, ZwpVirtualKeyboardManagerV1, _>(
                PROTOCOL_VERSION,
                VirtualKeyboardGlobalData {
                    filter: Box::new(|client: &Client| {
                        security::client_may_use(
                            client,
                            sweets_config::PermissionProtocol::VirtualInput,
                        )
                    }),
                },
            ),
            devices: ResourceQuota::new(VIRTUAL_KEYBOARD_LIMIT),
            next_keymap_id: 1,
            physical_keymap: compile_physical_keymap(config)?,
            activation: VirtualKeymapActivation::default(),
        })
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
            modifiers: Mutex::new(VirtualModifiers::default()),
            sent_to: Mutex::new(Vec::new()),
        })
    }

    fn active_keymap_is(&self, owner: KeyboardSource, id: u64) -> bool {
        self.activation.is(owner, id)
    }

    fn activate_keymap(&mut self, owner: KeyboardSource, keymap: Arc<VirtualKeymap>) -> bool {
        self.activation.activate(owner, keymap)
    }

    fn take_restoration(&mut self) -> Option<(Arc<KeymapFile>, Vec<WlKeyboard>, KeyboardSource)> {
        let active = self.activation.take()?;
        let recipients = std::mem::take(
            &mut *active
                .keymap
                .sent_to
                .lock()
                .expect("virtual keymap recipient lock poisoned"),
        );
        Some((self.physical_keymap.clone(), recipients, active.owner))
    }

    pub(in crate::protocol) fn prepare_physical_keymap(
        &self,
        config: &sweets_config::KeyboardConfig,
    ) -> Result<Arc<KeymapFile>, KeyboardError> {
        compile_physical_keymap(config)
    }

    pub(in crate::protocol) fn commit_physical_keymap(&mut self, keymap: Arc<KeymapFile>) {
        self.physical_keymap = keymap;
    }
}

impl State {
    /// restore the seat keymap after direct virtual-keyboard delivery.
    pub(crate) fn restore_physical_keyboard_after_virtual(&mut self, reason: &'static str) -> bool {
        let Some((keymap, recipients, owner)) = self.virtual_keyboard.take_restoration() else {
            return false;
        };
        let modifiers = VirtualModifiers::from_physical(self.keyboard.modifier_state());
        let serial = SERIAL_COUNTER.next_serial();
        let mut restored = 0_usize;
        for keyboard in recipients {
            if let Err(error) = keymap.send(&keyboard) {
                warn!(%error, ?owner, %reason, "could not restore the physical keymap");
                continue;
            }
            keyboard.modifiers(
                serial.into(),
                modifiers.depressed,
                modifiers.latched,
                modifiers.locked,
                modifiers.group,
            );
            restored += 1;
        }
        debug!(?owner, %reason, recipients = restored, "restored the physical keyboard source");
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
                        source: KeyboardSource::new_auxiliary(),
                        keymap: Mutex::new(None),
                    },
                );
                debug!(
                    active = state.virtual_keyboard.devices.active(),
                    "created a trusted virtual keyboard"
                );
            }
            _ => unhandled::request(manager),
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
                        state.input_state().cancel_tap_candidate();
                        if state
                            .virtual_keyboard
                            .activation
                            .active
                            .as_ref()
                            .is_some_and(|active| active.owner == data.source)
                        {
                            state
                                .restore_physical_keyboard_after_virtual("virtual-keymap-replaced");
                        }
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
                state.input_state().cancel_tap_candidate();
                state.notify_user_activity(InputOrigin::VirtualKeyboard);
                let backend_state = if key_state == 1 {
                    BackendKeyState::Pressed
                } else {
                    BackendKeyState::Released
                };
                let Some(raw_keycode) = key.checked_add(8) else {
                    warn!(key, "ignored an overflowing virtual-keyboard keycode");
                    return;
                };
                let Some(keyboard) = data.seat.get_keyboard() else {
                    return;
                };
                let transitioned = keyboard
                    .input_from_source(
                        data.source,
                        state,
                        Keycode::new(raw_keycode),
                        backend_state,
                        SERIAL_COUNTER.next_serial(),
                        time,
                        |_state, _modifiers, _keysym| FilterResult::Intercept(()),
                    )
                    .is_some();
                if !transitioned {
                    return;
                }
                ensure_virtual_keymap_active(state, data, &keymap);
                with_focused_keyboards(data, |keyboard| {
                    let wire_state = if key_state == 1 {
                        WlKeyState::Pressed
                    } else {
                        WlKeyState::Released
                    };
                    keyboard.key(SERIAL_COUNTER.next_serial().into(), time, key, wire_state);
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
                state.input_state().cancel_tap_candidate();
                *keymap
                    .modifiers
                    .lock()
                    .expect("virtual keymap modifier lock poisoned") = VirtualModifiers {
                    depressed: mods_depressed,
                    latched: mods_latched,
                    locked: mods_locked,
                    group,
                };
                ensure_virtual_keymap_active(state, data, &keymap);
                with_focused_keyboards(data, |keyboard| {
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
            _ => unhandled::request(resource),
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        _resource: &ZwpVirtualKeyboardV1,
        data: &VirtualKeyboardUserData,
    ) {
        state.restore_physical_keyboard_after_virtual("virtual-source-disconnected");
        if let Some(keyboard) = data.seat.get_keyboard() {
            keyboard.release_source(state, data.source);
        }
        state.virtual_keyboard.release();
        debug!(
            active = state.virtual_keyboard.devices.active(),
            "removed a trusted virtual keyboard"
        );
    }
}

fn compile_physical_keymap(
    config: &sweets_config::KeyboardConfig,
) -> Result<Arc<KeymapFile>, KeyboardError> {
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_names(
        &context,
        config.rules(),
        config.model(),
        config.layout(),
        config.variant(),
        (!config.options().is_empty()).then(|| config.options().to_owned()),
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .ok_or(KeyboardError::BadKeymap)?;
    Ok(Arc::new(KeymapFile::new(&keymap)))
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

fn ensure_virtual_keymap_active(
    state: &mut State,
    data: &VirtualKeyboardUserData,
    keymap: &Arc<VirtualKeymap>,
) {
    if !state
        .virtual_keyboard
        .active_keymap_is(data.source, keymap.id)
        && state.virtual_keyboard.activation.active.is_some()
    {
        state.restore_physical_keyboard_after_virtual("virtual-source-switched");
    }
    let keymap_changed = state
        .virtual_keyboard
        .activate_keymap(data.source, keymap.clone());
    let modifiers = *keymap
        .modifiers
        .lock()
        .expect("virtual keymap modifier lock poisoned");
    for keyboard in focused_keyboards(data) {
        let already_sent = keymap
            .sent_to
            .lock()
            .expect("virtual keymap recipient lock poisoned")
            .iter()
            .any(|sent| sent.id() == keyboard.id());
        if !keymap_changed && already_sent {
            continue;
        }
        if let Err(error) = keymap.file.send(&keyboard) {
            warn!(%error, "could not send a virtual keymap to the focused client");
            continue;
        }
        keyboard.modifiers(
            SERIAL_COUNTER.next_serial().into(),
            modifiers.depressed,
            modifiers.latched,
            modifiers.locked,
            modifiers.group,
        );
        if !already_sent {
            keymap
                .sent_to
                .lock()
                .expect("virtual keymap recipient lock poisoned")
                .push(keyboard);
        }
    }
}

fn with_focused_keyboards(
    data: &VirtualKeyboardUserData,
    mut callback: impl FnMut(smithay::reexports::wayland_server::protocol::wl_keyboard::WlKeyboard),
) {
    for keyboard in focused_keyboards(data) {
        callback(keyboard);
    }
}

fn focused_keyboards(data: &VirtualKeyboardUserData) -> Vec<WlKeyboard> {
    let Some(handle) = data.seat.get_keyboard() else {
        return Vec::new();
    };
    let Some(client) = handle
        .current_focus()
        .and_then(|focus| focus.wl_surface_owned())
        .and_then(|surface| surface.client())
    else {
        return Vec::new();
    };
    handle.client_keyboards(&client).collect()
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        sync::{Arc, Mutex},
    };

    use rustix::fs::MemfdFlags;
    use smithay::input::keyboard::{KeyboardSource, ModifiersState, SerializedMods};

    use super::{
        KeymapFormat, VIRTUAL_KEYMAP_BYTES_LIMIT, VirtualKeymap, VirtualKeymapActivation,
        VirtualModifiers, load_keymap,
    };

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

    fn test_virtual_keymap(id: u64) -> Arc<VirtualKeymap> {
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
        .expect("compile test keymap");
        Arc::new(VirtualKeymap {
            id,
            file: smithay::input::keyboard::KeymapFile::new(&keymap),
            modifiers: Mutex::new(VirtualModifiers::default()),
            sent_to: Mutex::new(Vec::new()),
        })
    }

    #[test]
    fn physical_input_boundary_clears_virtual_keymap_ownership() {
        let source = KeyboardSource::new_auxiliary();
        let keymap = test_virtual_keymap(41);
        let mut activation = VirtualKeymapActivation::default();

        assert!(activation.activate(source, keymap.clone()));
        assert!(!activation.activate(source, keymap.clone()));
        let restored = activation.take().expect("active virtual keymap");
        assert_eq!(restored.owner, source);
        assert_eq!(restored.keymap.id, 41);
        assert!(activation.take().is_none());

        // once a physical-input boundary restores the map, the same virtual source must send its
        // keymap again instead of inheriting a stale "active" decision.
        assert!(activation.activate(source, keymap));
    }

    #[test]
    fn disconnect_restoration_clears_owner_and_preserves_physical_modifier_masks() {
        let source = KeyboardSource::new_auxiliary();
        let keymap = test_virtual_keymap(73);
        let mut activation = VirtualKeymapActivation::default();
        assert!(activation.activate(source, keymap));
        let disconnected = activation.take().expect("disconnected virtual source");
        assert_eq!(disconnected.owner, source);
        assert!(activation.take().is_none());

        let physical = ModifiersState {
            serialized: SerializedMods {
                depressed: 0x11,
                latched: 0x22,
                locked: 0x44,
                layout_effective: 3,
            },
            ..ModifiersState::default()
        };

        assert_eq!(
            VirtualModifiers::from_physical(physical),
            VirtualModifiers {
                depressed: 0x11,
                latched: 0x22,
                locked: 0x44,
                group: 3,
            }
        );
    }
}
