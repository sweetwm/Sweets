use std::{os::unix::net::UnixStream, sync::Arc};

use smithay::{
    reexports::wayland_server::{
        Client, DataInit, Dispatch, Display, DisplayHandle, Resource,
        protocol::wl_surface::{self, WlSurface},
    },
    wayland::compositor::{Barrier, Blocker, BlockerState},
};

use super::{CLIENT_ACQUIRE_WAIT_LIMIT, ExplicitSyncState, SurfaceAcquireBlocker};

#[test]
fn explicit_sync_starts_unadvertised_and_bounded() {
    let state = ExplicitSyncState::new();
    let snapshot = state.snapshot();
    assert!(!snapshot.supported);
    assert!(!snapshot.effective);
    assert_eq!(snapshot.pending_acquire_waits, 0);
    assert!(snapshot.acquire_wait_limit > CLIENT_ACQUIRE_WAIT_LIMIT);
}

struct TestDisplay;

impl Dispatch<WlSurface, ()> for TestDisplay {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlSurface,
        _: wl_surface::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

#[test]
fn destroying_one_surface_releases_only_its_transaction_blocker() {
    let display = Display::<TestDisplay>::new().expect("private Wayland display");
    let mut handle = display.handle();
    let (connection, _peer) = UnixStream::pair().expect("test socket pair");
    let client = handle
        .insert_client(connection, Arc::new(()))
        .expect("test client");
    let parent = client
        .create_resource::<WlSurface, _, TestDisplay>(&handle, 1, ())
        .expect("parent surface");
    let child = client
        .create_resource::<WlSurface, _, TestDisplay>(&handle, 1, ())
        .expect("child surface");
    let parent_acquire = Barrier::new(false);
    let child_acquire = Barrier::new(false);
    let parent_blocker = SurfaceAcquireBlocker {
        surface: parent.downgrade(),
        acquire: parent_acquire.clone(),
    };
    let child_blocker = SurfaceAcquireBlocker {
        surface: child.downgrade(),
        acquire: child_acquire.clone(),
    };

    assert_eq!(child_blocker.state(), BlockerState::Pending);
    handle
        .backend_handle()
        .destroy_object::<TestDisplay>(&child.id())
        .expect("destroy child");
    assert_eq!(child_blocker.state(), BlockerState::Released);
    assert!(!child_acquire.is_signaled());
    assert_eq!(parent_blocker.state(), BlockerState::Pending);
    parent_acquire.signal();
    assert_eq!(parent_blocker.state(), BlockerState::Released);
}
