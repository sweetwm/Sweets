use std::{
    os::fd::OwnedFd,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use smithay::{
    backend::input::InputTime,
    input::{
        dnd::{DndAction, GrabType, Source, SourceMetadata},
        pointer::ButtonEvent,
    },
    reexports::wayland_server::Display,
    utils::{IsAlive, SERIAL_COUNTER},
    wayland::selection::data_device::WaylandDndGrabHandler,
};

use super::{State, WlDndAction, choose_dnd_action};

#[derive(Clone)]
struct TestSource {
    cancelled: Arc<AtomicBool>,
}

impl IsAlive for TestSource {
    fn alive(&self) -> bool {
        true
    }
}

impl Source for TestSource {
    fn metadata(&self) -> Option<SourceMetadata> {
        Some(SourceMetadata::default())
    }

    fn choose_action(&self, _action: DndAction) {}

    fn send(&self, _mime_type: &str, _fd: OwnedFd) {}

    fn drop_performed(&self) {}

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    fn finished(&self) {}
}

#[test]
fn action_choice_respects_preference_then_file_move_fallback() {
    let available = WlDndAction::Copy | WlDndAction::Move;
    assert_eq!(
        choose_dnd_action(available, WlDndAction::Copy),
        WlDndAction::Copy
    );
    assert_eq!(
        choose_dnd_action(available, WlDndAction::Ask),
        WlDndAction::Move
    );
    assert_eq!(
        choose_dnd_action(WlDndAction::Ask, WlDndAction::None),
        WlDndAction::Ask
    );
}

#[test]
fn active_drag_cancels_source_and_releases_pointer_grab() {
    let display = Display::<State>::new().expect("test Wayland display");
    let config = sweets_config::Config::default();
    let (_cursor_worker, cursor_loader, _cursor_results) =
        crate::cursor::CursorWorker::start().expect("test cursor worker");
    let cursor_theme = crate::cursor::CursorThemeState::new(config.cursor(), cursor_loader);
    let mut state = State::new(&display.handle(), &config, cursor_theme, None).expect("test state");
    let pointer = state.pointer();
    let serial = SERIAL_COUNTER.next_serial();
    pointer.button(
        &mut state,
        &ButtonEvent {
            button: 0x110,
            state: smithay::backend::input::ButtonState::Pressed,
            serial,
            time: InputTime::from_millis(1),
        },
    );
    let seat = state.seat.clone();
    let stale_cancelled = Arc::new(AtomicBool::new(false));
    WaylandDndGrabHandler::dnd_requested(
        &mut state,
        TestSource {
            cancelled: Arc::clone(&stale_cancelled),
        },
        None,
        seat.clone(),
        SERIAL_COUNTER.next_serial(),
        GrabType::Pointer,
    );
    assert!(stale_cancelled.load(Ordering::Acquire));
    assert!(pointer.is_grabbed());

    let cancelled = Arc::new(AtomicBool::new(false));
    WaylandDndGrabHandler::dnd_requested(
        &mut state,
        TestSource {
            cancelled: Arc::clone(&cancelled),
        },
        None,
        seat,
        serial,
        GrabType::Pointer,
    );

    assert!(pointer.is_grabbed());
    state.toggle_overview(None);
    assert!(
        !state.overview_open(),
        "unrecognized drags cannot navigate Overview"
    );
    state.cancel_dnd_grab();
    assert!(!pointer.is_grabbed());
    assert!(cancelled.load(Ordering::Acquire));
}

#[test]
fn unrelated_client_disconnect_does_not_cancel_active_drag() {
    let display = Display::<State>::new().expect("test Wayland display");
    let config = sweets_config::Config::default();
    let (_cursor_worker, cursor_loader, _cursor_results) =
        crate::cursor::CursorWorker::start().expect("test cursor worker");
    let cursor_theme = crate::cursor::CursorThemeState::new(config.cursor(), cursor_loader);
    let mut state = State::new(&display.handle(), &config, cursor_theme, None).expect("test state");
    let pointer = state.pointer();
    let serial = SERIAL_COUNTER.next_serial();
    pointer.button(
        &mut state,
        &ButtonEvent {
            button: 0x110,
            state: smithay::backend::input::ButtonState::Pressed,
            serial,
            time: InputTime::from_millis(1),
        },
    );

    let cancelled = Arc::new(AtomicBool::new(false));
    let seat = state.seat.clone();
    WaylandDndGrabHandler::dnd_requested(
        &mut state,
        TestSource {
            cancelled: Arc::clone(&cancelled),
        },
        None,
        seat,
        serial,
        GrabType::Pointer,
    );
    assert!(pointer.is_grabbed());

    state.disconnect_pending.store(true, Ordering::Release);
    state.prune_disconnected_surfaces();

    assert!(pointer.is_grabbed());
    assert!(!cancelled.load(Ordering::Acquire));

    state.cancel_dnd_grab();
    assert!(!pointer.is_grabbed());
    assert!(cancelled.load(Ordering::Acquire));
}
