use super::{LockPhase, LockPrune, all_secure};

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
