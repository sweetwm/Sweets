use super::{LockPhase, LockPrune, SessionLock, all_secure};
use crate::protocol::State;
use smithay::reexports::wayland_server::Display;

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
