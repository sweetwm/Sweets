use smithay::backend::input::InputTime;

use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek},
    os::fd::OwnedFd,
    sync::{Arc, Mutex, PoisonError},
};

use smithay::{
    backend::input::{KeyState as BackendKeyState, Keycode},
    input::{
        Seat,
        keyboard::{KeyboardSource, KeymapFile, ModifiersState},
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
    utils::{SERIAL_COUNTER, Serial},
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
    focus_epoch: u64,
    keys: HashMap<KeyboardSource, VirtualKeyboardKeys>,
    delivery: HashMap<Keycode, KeyDelivery>,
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum VirtualKeyRoute {
    Source,
    InputMethod,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum KeyDelivery {
    Client,
    InputMethod,
}

#[derive(Debug, Default)]
struct VirtualKeyboardKeys {
    held: HashMap<Keycode, VirtualKeyRoute>,
    focus_epoch: u64,
}

impl VirtualKeyboardKeys {
    fn refresh_focus(&mut self, epoch: u64) {
        if self.focus_epoch != epoch {
            self.held
                .retain(|_, route| *route == VirtualKeyRoute::Source);
            self.focus_epoch = epoch;
        }
    }

    fn transition(
        &mut self,
        key: Keycode,
        state: BackendKeyState,
        input_method: bool,
        epoch: u64,
    ) -> Option<VirtualKeyRoute> {
        self.refresh_focus(epoch);
        match state {
            BackendKeyState::Pressed => {
                if self.held.contains_key(&key) {
                    return None;
                }
                let route = if input_method {
                    VirtualKeyRoute::InputMethod
                } else {
                    VirtualKeyRoute::Source
                };
                self.held.insert(key, route);
                Some(route)
            }
            BackendKeyState::Released => self.held.remove(&key),
        }
    }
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
    pub(in crate::protocol) fn new(display: &DisplayHandle, physical_keymap: KeymapFile) -> Self {
        Self {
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
            physical_keymap: Arc::new(physical_keymap),
            activation: VirtualKeymapActivation::default(),
            focus_epoch: 0,
            keys: HashMap::new(),
            delivery: HashMap::new(),
        }
    }

    fn reserve(&mut self) -> bool {
        self.devices.reserve()
    }

    pub(in crate::protocol) fn advance_focus_epoch(&mut self) {
        self.focus_epoch = self.focus_epoch.wrapping_add(1);
        self.delivery.clear();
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
                .unwrap_or_else(PoisonError::into_inner),
        );
        Some((self.physical_keymap.clone(), recipients, active.owner))
    }

    pub(in crate::protocol) fn commit_physical_keymap(&mut self, keymap: KeymapFile) {
        self.physical_keymap = Arc::new(keymap);
    }
}

impl State {
    /// first aggregate press determines whether the IME or client receives its release
    pub(crate) fn route_physical_key_delivery(
        &mut self,
        key: Keycode,
        key_state: BackendKeyState,
        serial: Serial,
        time: InputTime,
    ) -> bool {
        let grabbed = self.input_method_keyboard_grab_active();
        match key_state {
            BackendKeyState::Pressed => {
                if grabbed {
                    self.virtual_keyboard
                        .delivery
                        .insert(key, KeyDelivery::InputMethod);
                }
            }
            BackendKeyState::Released => {
                if self.virtual_keyboard.delivery.remove(&key) == Some(KeyDelivery::Client)
                    && grabbed
                {
                    let modifiers = self.keyboard.modifier_state().serialized;
                    for keyboard in focused_keyboards(&self.seat) {
                        keyboard.key(
                            serial.into(),
                            time.millis(),
                            key.raw() - 8,
                            WlKeyState::Released,
                        );
                        keyboard.modifiers(
                            serial.into(),
                            modifiers.depressed,
                            modifiers.latched,
                            modifiers.locked,
                            modifiers.layout_effective,
                        );
                    }
                    return true;
                }
            }
        }
        false
    }

    /// a held virtual key, as the request handler records it
    #[cfg(test)]
    pub(in crate::protocol) fn hold_virtual_key_for_test(&mut self, key: Keycode) {
        let source = KeyboardSource::new_auxiliary();
        let epoch = self.virtual_keyboard.focus_epoch;
        self.virtual_keyboard
            .keys
            .entry(source)
            .or_default()
            .transition(key, BackendKeyState::Pressed, false, epoch);
        let keyboard = self.keyboard.clone();
        keyboard.input_intercept(source, self, key, BackendKeyState::Pressed, |_, _, _| ());
    }

    /// nothing a virtual keyboard holds may reach the lock screen, and its own releases are
    /// ignored until unlock
    pub(in crate::protocol) fn release_virtual_keyboards_for_lock(&mut self) {
        let sources = self.virtual_keyboard.keys.keys().copied();
        for source in sources.collect::<Vec<_>>() {
            self.release_virtual_keyboard(source, "session-lock");
        }
    }

    fn release_virtual_keyboard(&mut self, source: KeyboardSource, reason: &'static str) {
        let mut keys = self
            .virtual_keyboard
            .keys
            .remove(&source)
            .unwrap_or_default();
        keys.refresh_focus(self.virtual_keyboard.focus_epoch);
        let relay_keys: Vec<_> = keys
            .held
            .iter()
            .filter_map(|(key, route)| (*route == VirtualKeyRoute::InputMethod).then_some(*key))
            .collect();
        if !self.is_session_locked() && !self.input_method_is_suspended() {
            for keyboard in focused_keyboards(&self.seat) {
                for key in &relay_keys {
                    keyboard.key(
                        SERIAL_COUNTER.next_serial().into(),
                        InputTime::now().millis(),
                        key.raw() - 8,
                        WlKeyState::Released,
                    );
                }
            }
        }
        self.restore_physical_keyboard_after_virtual(reason);
        let keyboard = self.keyboard.clone();
        for (key, route) in keys.held {
            if route != VirtualKeyRoute::Source {
                continue;
            }
            let Some(((), modifiers_changed)) = keyboard.input_intercept(
                source,
                self,
                key,
                BackendKeyState::Released,
                |_, _, _| (),
            ) else {
                continue;
            };
            if self.input_state().retire_paired_release(key) {
                if modifiers_changed && !keyboard.is_grabbed() {
                    keyboard.advertise_modifier_state(self);
                }
                continue;
            }
            let delivery = self
                .virtual_keyboard
                .delivery
                .remove(&key)
                .unwrap_or(KeyDelivery::Client);
            if self.is_session_locked() || self.input_method_is_suspended() {
                continue;
            }
            if delivery == KeyDelivery::Client && self.input_method_keyboard_grab_active() {
                let modifiers = keyboard.modifier_state().serialized;
                for keyboard in focused_keyboards(&self.seat) {
                    let serial = SERIAL_COUNTER.next_serial();
                    keyboard.key(
                        serial.into(),
                        InputTime::now().millis(),
                        key.raw() - 8,
                        WlKeyState::Released,
                    );
                    keyboard.modifiers(
                        serial.into(),
                        modifiers.depressed,
                        modifiers.latched,
                        modifiers.locked,
                        modifiers.layout_effective,
                    );
                }
            } else {
                keyboard.input_forward(
                    self,
                    key,
                    BackendKeyState::Released,
                    SERIAL_COUNTER.next_serial(),
                    InputTime::now(),
                    modifiers_changed,
                );
            }
        }
        keyboard.release_source(self, source);
    }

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
        client: &Client,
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
                        state.input_state().cancel_binding_hold();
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
                        *data.keymap.lock().unwrap_or_else(PoisonError::into_inner) = Some(keymap);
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
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone()
                else {
                    resource.post_error(
                        zwp_virtual_keyboard_v1::Error::NoKeymap,
                        "`key` sent before keymap",
                    );
                    return;
                };
                state.input_state().cancel_tap_candidate();
                state.input_state().cancel_binding_hold();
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
                let keycode = Keycode::new(raw_keycode);
                let input_method = state.client_is_input_method(client);
                let epoch = state.virtual_keyboard.focus_epoch;
                let Some(route) = state
                    .virtual_keyboard
                    .keys
                    .entry(data.source)
                    .or_default()
                    .transition(keycode, backend_state, input_method, epoch)
                else {
                    return;
                };
                // IME forwarding must not hold a second copy of the physical key it just received
                if route == VirtualKeyRoute::Source {
                    let Some(((), modifiers_changed)) = keyboard.input_intercept(
                        data.source,
                        state,
                        keycode,
                        backend_state,
                        |_state, _modifiers, _keysym| (),
                    ) else {
                        return;
                    };
                    if backend_state == BackendKeyState::Released
                        && state.input_state().retire_paired_release(keycode)
                    {
                        if modifiers_changed && !keyboard.is_grabbed() {
                            keyboard.advertise_modifier_state(state);
                        }
                        return;
                    }
                    let delivery = match backend_state {
                        BackendKeyState::Pressed => {
                            state
                                .virtual_keyboard
                                .delivery
                                .insert(keycode, KeyDelivery::Client);
                            KeyDelivery::Client
                        }
                        BackendKeyState::Released => state
                            .virtual_keyboard
                            .delivery
                            .remove(&keycode)
                            .unwrap_or(KeyDelivery::Client),
                    };
                    if delivery == KeyDelivery::InputMethod
                        && state.input_method_keyboard_grab_active()
                    {
                        keyboard.input_forward(
                            state,
                            keycode,
                            backend_state,
                            SERIAL_COUNTER.next_serial(),
                            InputTime::from_millis(time),
                            modifiers_changed,
                        );
                        return;
                    }
                }
                if route == VirtualKeyRoute::InputMethod && state.input_method_is_suspended() {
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
                if state.client_is_input_method(client) && state.input_method_is_suspended() {
                    return;
                }
                let Some(keymap) = data
                    .keymap
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone()
                else {
                    resource.post_error(
                        zwp_virtual_keyboard_v1::Error::NoKeymap,
                        "`modifiers` sent before keymap",
                    );
                    return;
                };
                state.input_state().cancel_tap_candidate();
                state.input_state().cancel_binding_hold();
                *keymap
                    .modifiers
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = VirtualModifiers {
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
        state.release_virtual_keyboard(data.source, "virtual-source-disconnected");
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
        .unwrap_or_else(PoisonError::into_inner);
    for keyboard in focused_keyboards(&data.seat) {
        let already_sent = keymap
            .sent_to
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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
                .unwrap_or_else(PoisonError::into_inner)
                .push(keyboard);
        }
    }
}

fn with_focused_keyboards(
    data: &VirtualKeyboardUserData,
    mut callback: impl FnMut(smithay::reexports::wayland_server::protocol::wl_keyboard::WlKeyboard),
) {
    for keyboard in focused_keyboards(&data.seat) {
        callback(keyboard);
    }
}

fn focused_keyboards(seat: &Seat<State>) -> Vec<WlKeyboard> {
    let Some(handle) = seat.get_keyboard() else {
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
