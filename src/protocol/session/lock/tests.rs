use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    sync::Arc,
};

use super::{LockPhase, LockPrune, SessionLock, all_secure};
use crate::{input::PointerButtonSource, protocol::State};
use smithay::{
    backend::input::{ButtonState, InputTime},
    input::keyboard::Keycode,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::wayland_server::{Display, backend::ObjectId},
};

#[test]
fn abandoned_lock_remains_secure_but_unconfirmed_request_does_not() {
    assert!(!LockPhase::WaitingForSurfaces.is_secure());
    assert!(LockPhase::Locking.is_secure());
    assert!(LockPhase::Locked.is_secure());
    assert!(LockPhase::Abandoned.is_secure());

    assert_eq!(
        LockPhase::WaitingForSurfaces.pending_owner_lost(),
        Some((LockPhase::Unlocked, LockPrune::Cancelled))
    );
    assert_eq!(
        LockPhase::Locking.pending_owner_lost(),
        Some((LockPhase::Abandoned, LockPrune::Abandoned))
    );
    assert_eq!(
        LockPhase::Locked.confirmed_owner_lost(),
        Some((LockPhase::Abandoned, LockPrune::Abandoned))
    );
}

#[test]
fn confirmation_requires_secure_presentation_on_every_output() {
    assert!(all_secure([]));
    assert!(all_secure([true, true, true]));
    assert!(!all_secure([true, false, true]));
}

fn lock() -> SessionLock {
    let display = Display::<State>::new().expect("test Wayland display");
    SessionLock::new(&display.handle())
}

#[test]
fn abandoned_notice_waits_once_and_stale_deadlines_cannot_show_it() {
    let mut lock = lock();
    lock.phase = LockPhase::Abandoned;
    lock.arm_notice();
    let first = lock.take_notice_deadline().expect("notice deadline").0;
    assert!(lock.take_notice_deadline().is_none());
    lock.clear_notice();
    assert!(!lock.show_notice(first));
    assert!(lock.take_notice_render_request(Vec::new()).is_none());

    lock.arm_notice();
    let second = lock.take_notice_deadline().expect("new notice deadline").0;
    assert_ne!(first, second);
    assert!(lock.show_notice(second));
    lock.arm_notice();
    assert!(lock.take_notice_deadline().is_none());
    let request = lock
        .take_notice_render_request(Vec::new())
        .expect("notice render request");
    lock.clear_notice();
    assert!(
        !lock.apply_notice_result(crate::notify::ModeIndicatorResult {
            revision: request.revision,
            indicators: vec![crate::notify::worker::OutputRaster::Rendered(
                crate::notify::RenderedOverlay {
                    output_name: "HL-1".to_owned(),
                    location: (0, 0).into(),
                    pixel_size: (2, 2).into(),
                    buffer_scale: 1,
                    pixels: vec![0; 16],
                }
            )],
        })
    );
    assert!(lock.notice.scene_elements().is_empty());
}

#[test]
fn locker_restart_is_bounded_and_resets_after_unlock() {
    let mut lock = lock();
    lock.phase = LockPhase::Locked;
    assert_eq!(lock.take_restart_attempt(), Some(1));
    assert_eq!(lock.take_restart_attempt(), Some(2));
    assert_eq!(lock.take_restart_attempt(), Some(3));
    assert_eq!(lock.take_restart_attempt(), None);
    assert!(lock.unlock());
    assert_eq!(lock.take_restart_attempt(), Some(1));
}

#[test]
fn restart_retry_waits_and_is_invalidated_by_replacement() {
    let mut lock = lock();
    lock.phase = LockPhase::Abandoned;
    assert_eq!(lock.take_restart_attempt(), Some(1));
    lock.arm_restart_retry();
    let (generation, delay) = lock.take_restart_retry_deadline().expect("retry deadline");
    assert_eq!(delay.as_secs(), 2);
    assert!(lock.accepts_restart_retry(generation));
    lock.clear_restart_retry();
    assert!(!lock.accepts_restart_retry(generation));
    lock.arm_restart_retry();
    assert_ne!(
        lock.take_restart_retry_deadline()
            .expect("second retry deadline")
            .0,
        generation
    );
    assert_eq!(lock.take_restart_attempt(), Some(2));
    assert_eq!(lock.take_restart_attempt(), Some(3));
    lock.arm_restart_retry();
    assert!(lock.take_restart_retry_deadline().is_none());
}

#[test]
fn notice_pixels_remain_until_a_replacement_maps_or_unlocks() {
    let mut lock = lock();
    lock.phase = LockPhase::Abandoned;
    lock.arm_notice();
    let generation = lock.take_notice_deadline().expect("notice deadline").0;
    assert!(lock.show_notice(generation));
    let request = lock
        .take_notice_render_request(Vec::new())
        .expect("render request");
    assert!(
        lock.apply_notice_result(crate::notify::ModeIndicatorResult {
            revision: request.revision,
            indicators: vec![crate::notify::worker::OutputRaster::Rendered(
                crate::notify::RenderedOverlay {
                    output_name: "HL-1".to_owned(),
                    location: (0, 0).into(),
                    pixel_size: (2, 2).into(),
                    buffer_scale: 1,
                    pixels: vec![0; 16],
                }
            )],
        })
    );
    assert_eq!(lock.scene_elements().len(), 1);
    lock.phase = LockPhase::Locked;
    assert_eq!(lock.scene_elements().len(), 1);
    lock.clear_notice();
    assert!(lock.scene_elements().is_empty());
    lock.phase = LockPhase::Unlocked;
    assert!(lock.scene_elements().is_empty());
}

fn state(display: &Display<State>) -> State {
    let config = sweets_config::Config::default();
    let (_worker, loader, _results) =
        crate::cursor::CursorWorker::start().expect("test cursor worker");
    let cursor = crate::cursor::CursorThemeState::new(config.cursor(), loader);
    State::new(&display.handle(), &config, cursor, None, false).expect("test state")
}

/// a locker on the wire, because Smithay builds a lock request only from a client
struct Locker(UnixStream);

impl Drop for Locker {
    fn drop(&mut self) {
        // closing is not enough while another test's new child still holds a copy
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

impl Locker {
    const REGISTRY: u32 = 2;
    const MANAGER: u32 = 3;
    const LOCK: u32 = 4;

    fn request(display: &mut Display<State>, state: &mut State) -> Self {
        let (socket, peer) = UnixStream::pair().expect("test socket pair");
        peer.set_nonblocking(true).expect("nonblocking peer");
        let data = state.new_connection_data(&socket);
        display
            .handle()
            .insert_client(socket, Arc::new(data))
            .expect("test client");
        let mut locker = Self(peer);
        locker.send(1, 1, &Self::REGISTRY.to_ne_bytes());
        let interface = b"ext_session_lock_manager_v1\0";
        let global = locker
            .events(display, state)
            .into_iter()
            .find(|(object, _, body)| *object == Self::REGISTRY && body[8..].starts_with(interface))
            .expect("session-lock global")
            .2;
        // name, interface, version 1, new object
        let mut bind = global[..8 + interface.len()].to_vec();
        bind.extend([1, Self::MANAGER].map(u32::to_ne_bytes).concat());
        locker.send(Self::REGISTRY, 0, &bind);
        locker.send(Self::MANAGER, 1, &Self::LOCK.to_ne_bytes());
        locker.events(display, state);
        locker
    }

    fn send(&mut self, object: u32, opcode: u32, body: &[u8]) {
        let size = u32::try_from(8 + body.len()).expect("short request");
        let header = [object, size << 16 | opcode].map(u32::to_ne_bytes).concat();
        self.0
            .write_all(&[&header, body].concat())
            .expect("request written");
    }

    fn events(
        &mut self,
        display: &mut Display<State>,
        state: &mut State,
    ) -> Vec<(u32, u32, Vec<u8>)> {
        display.dispatch_clients(state).expect("client requests");
        display.flush_clients().expect("client events");
        let mut bytes = Vec::new();
        let _ = self.0.read_to_end(&mut bytes);
        let word = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().expect("word"));
        let mut events = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let size = (word(at + 4) >> 16) as usize;
            events.push((
                word(at),
                word(at + 4) & 0xffff,
                bytes[at + 8..at + size].to_vec(),
            ));
            at += size;
        }
        events
    }
}

fn output(name: &str) -> Output {
    let output = Output::new(
        name.to_owned(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: String::new(),
            model: String::new(),
            serial_number: String::new(),
        },
    );
    let mode = Mode {
        size: (800, 600).into(),
        refresh: 60_000,
    };
    output.change_current_state(Some(mode), None, None, Some((0, 0).into()));
    output
}

#[test]
fn a_replacement_locker_is_confirmed_only_once_every_output_is_covered() {
    let mut display = Display::<State>::new().expect("test Wayland display");
    let mut state = state(&display);
    let outputs = [output("A"), output("B")];
    let active = outputs
        .iter()
        .map(|output| (output.clone(), (800, 600).into()));
    state.sync_outputs(&display.handle(), active.collect());

    // the first locker died after only one output had shown a secure frame
    state.session_lock.phase = LockPhase::Abandoned;
    state.session_lock_output_presented(&outputs[0]);
    let first = Locker::request(&mut display, &mut state);
    assert_eq!(state.session_lock.phase, LockPhase::Locking);
    assert!(state.session_lock.lock.is_none());

    // that replacement dies too, and the next one has to wait as well
    drop(first);
    display.dispatch_clients(&mut state).expect("disconnect");
    assert_eq!(state.session_lock.prune_dead(), LockPrune::Abandoned);
    let mut second = Locker::request(&mut display, &mut state);
    assert_eq!(state.session_lock.phase, LockPhase::Locking);
    state.session_lock_output_presented(&outputs[1]);
    assert_eq!(state.session_lock.phase, LockPhase::Locked);
    assert_eq!(
        second.events(&mut display, &mut state),
        [(Locker::LOCK, 0, Vec::new())],
        "the replacement is told `locked` once"
    );

    // with every output covered, a later replacement does not wait for a frame
    drop(second);
    display.dispatch_clients(&mut state).expect("disconnect");
    assert_eq!(state.session_lock.prune_dead(), LockPrune::Abandoned);
    let _third = Locker::request(&mut display, &mut state);
    assert_eq!(state.session_lock.phase, LockPhase::Locked);
}

#[test]
fn input_held_as_the_lock_starts_does_not_outlive_it() {
    const LEFT: u32 = 0x110;
    const RIGHT: u32 = 0x111;
    let display = Display::<State>::new().expect("test Wayland display");
    let mut state = state(&display);
    let physical = PointerButtonSource::Physical("test".into());
    let virtual_pointer = PointerButtonSource::Virtual(ObjectId::null());
    let press = ButtonState::Pressed;
    state.pointer_button(LEFT, press, InputTime::from_millis(1), &physical);
    state.pointer_button(RIGHT, press, InputTime::from_millis(1), &virtual_pointer);
    state.hold_virtual_key_for_test(Keycode::new(50));
    assert!(state.pointer().is_grabbed());
    assert!(state.keyboard.modifier_state().shift);

    // the same calls as in `enter_secure_lock`, which needs a running compositor
    state.session_lock.phase = LockPhase::Locking;
    state.release_pointer_for_lock();
    state.release_virtual_keyboards_for_lock();

    assert!(
        !state.pointer().is_grabbed(),
        "the hidden window kept input"
    );
    assert!(!state.keyboard.modifier_state().shift);
    assert!(!state.input.pointer_button_is_pressed(RIGHT));
    // the physical button is still down, and nobody is told when it comes up
    assert!(state.input.button_is_suppressed(LEFT));
    let release = ButtonState::Released;
    state.pointer_button(LEFT, release, InputTime::from_millis(2), &physical);
    assert!(!state.input.button_is_suppressed(LEFT));
    assert!(!state.input.pointer_buttons_are_pressed());
}
