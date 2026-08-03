use super::{CLIENT_ACQUIRE_WAIT_LIMIT, ExplicitSyncState};

#[test]
fn explicit_sync_starts_unadvertised_and_bounded() {
    let state = ExplicitSyncState::new();
    let snapshot = state.snapshot();
    assert!(!snapshot.supported);
    assert!(!snapshot.effective);
    assert_eq!(snapshot.pending_acquire_waits, 0);
    assert!(snapshot.acquire_wait_limit > CLIENT_ACQUIRE_WAIT_LIMIT);
}
