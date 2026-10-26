use super::*;
use sweets_ipc::{ErrorCode, EventResumeStatus};

#[test]
fn activity_coalesces_device_changes_without_periodic_work() {
    let now = Instant::now();
    let mut activity = InputActivity::default();
    activity.observe("mouse");
    assert!(activity.publish(now).is_none());
    activity.set_enabled(true, 0);
    activity.observe("mouse");
    assert_eq!(
        activity.publish(now).expect("first device").input,
        Some(InputId("mouse".into()))
    );
    for _ in 0..1000 {
        activity.observe("mouse");
    }
    assert!(activity.deadline(now).is_none());
    activity.observe("keyboard");
    activity.observe("receiver");
    assert!(activity.publish(now + Duration::from_millis(99)).is_none());
    assert_eq!(activity.snapshot().input, Some(InputId("mouse".into())));
    assert_eq!(
        activity
            .publish(now + PUBLISH_INTERVAL)
            .expect("coalesced device")
            .input,
        Some(InputId("receiver".into()))
    );
    assert!(activity.deadline(now + PUBLISH_INTERVAL).is_none());
    activity.observe("keyboard");
    activity.observe("receiver");
    assert!(activity.deadline(now + PUBLISH_INTERVAL).is_none());
}

#[test]
fn removal_clears_published_and_pending_devices_before_id_reuse() {
    let now = Instant::now();
    let mut activity = InputActivity::default();
    activity.set_enabled(true, 0);
    activity.observe("event1");
    activity.publish(now).expect("first device");
    activity.observe("event2");
    activity.remove("event2");
    activity.retain(|id| id != "event1");
    assert!(activity.snapshot().input.is_none());
    assert!(
        activity
            .publish(now + PUBLISH_INTERVAL)
            .expect("removal invalidation")
            .input
            .is_none()
    );
    activity.observe("event1");
    assert!(activity.publish(now + PUBLISH_INTERVAL).is_none());
    assert_eq!(
        activity
            .publish(now + PUBLISH_INTERVAL * 2)
            .expect("reused device requires new activity")
            .input,
        Some(InputId("event1".into()))
    );
}

#[test]
fn disconnect_and_lock_clear_activity_and_break_replay_continuity() {
    let mut ipc = IpcServer::disabled();
    ipc.replay.begin(0);
    ipc.mark_subscribed(1, false, true);
    let unobserved = ipc.sequence();
    ipc.mark_subscribed(2, true, true);
    assert_eq!(
        ipc.replay_events(EventReplayQuery {
            after: unobserved,
            filters: vec![EventFilter::InputActivity],
        })
        .expect_err("first observation cannot cover earlier idle time")
        .code,
        ErrorCode::TooOld
    );
    ipc.activity.observe("keyboard");
    ipc.activity
        .publish(Instant::now())
        .expect("published device");
    let query = EventReplayQuery {
        after: ipc.sequence(),
        filters: vec![EventFilter::InputActivity],
    };
    assert!(ipc.replay_events(query.clone()).is_ok());
    ipc.close_client(2);
    assert!(ipc.has_subscribers());
    assert!(!ipc.activity.enabled());
    assert!(ipc.activity.snapshot().input.is_none());
    assert_eq!(
        ipc.replay_events(query.clone())
            .expect_err("unobserved interval")
            .code,
        ErrorCode::TooOld
    );
    assert_eq!(
        ipc.resume_events(query.clone())
            .expect("resume recovery")
            .status,
        EventResumeStatus::TooOld
    );
    ipc.mark_subscribed(3, true, true);
    assert_eq!(
        ipc.replay_events(query.clone())
            .expect_err("old interval")
            .code,
        ErrorCode::TooOld
    );
    ipc.activity.observe("mouse");
    ipc.pause_input_activity();
    ipc.activity.observe("password keyboard");
    assert!(ipc.activity.snapshot().input.is_none());
    assert!(ipc.activity.deadline(Instant::now()).is_none());
    let mut future = query;
    future.after = ipc.sequence() + 1;
    assert_eq!(
        ipc.resume_events(future).expect_err("future cursor").code,
        ErrorCode::InvalidRequest
    );
    let sequence = ipc.sequence();
    ipc.activity.set_enabled(true, sequence);
    assert!(ipc.activity.publish(Instant::now()).is_none());
}

#[test]
fn activity_delivery_uses_opt_in_filter_and_bounded_global_replay() {
    use crate::{
        compositor::State,
        ipc::{IpcConnection, delivery::Client},
    };
    use calloop::{Dispatcher, EventLoop, Interest, Mode, PostAction, generic::Generic};
    use std::{cell::RefCell, io::Read, os::unix::net::UnixStream, rc::Rc};

    let event_loop = EventLoop::<State>::try_new().expect("event loop");
    let handle = event_loop.handle();
    let mut ipc = IpcServer::disabled();
    ipc.replay.begin(0);
    let mut peers = Vec::new();
    for (id, filter) in [(1, EventFilter::Input), (2, EventFilter::InputActivity)] {
        let (server, client) = UnixStream::pair().expect("socket pair");
        server.set_nonblocking(true).expect("nonblocking server");
        client.set_nonblocking(true).expect("nonblocking client");
        let connection = IpcConnection::new(server, id, Rc::new(RefCell::new(None)));
        connection.subscribe(vec![filter]);
        let dispatcher = Dispatcher::new(
            Generic::new(connection, Interest::READ, Mode::Level),
            |_, _, _: &mut State| Ok(PostAction::Continue),
        );
        let token = handle
            .register_dispatcher(dispatcher.clone())
            .expect("subscriber registration");
        ipc.clients.insert(id, Client::new(token, dispatcher));
        ipc.mark_subscribed(id, filter == EventFilter::InputActivity, true);
        peers.push(client);
    }
    let boundary = ipc.sequence();
    ipc.activity.observe("event7");
    ipc.publish_input_activity(Instant::now(), &handle);
    let mut bytes = Vec::new();
    assert_eq!(
        peers[0]
            .read_to_end(&mut bytes)
            .expect_err("ordinary input stays silent")
            .kind(),
        std::io::ErrorKind::WouldBlock
    );
    let mut frame = [0_u8; 1024];
    let len = peers[1].read(&mut frame).expect("activity notification");
    let event = sweets_ipc::decode_event(&frame[..len]).expect("bounded event frame");
    assert_eq!(
        event.event,
        EventKind::InputActivity(InputActivitySnapshot {
            input: Some(InputId("event7".into()))
        })
    );
    assert_eq!(
        ipc.activity.snapshot().input,
        Some(InputId("event7".into()))
    );
    let query = EventReplayQuery {
        after: boundary,
        filters: vec![EventFilter::InputActivity],
    };
    assert_eq!(
        ipc.replay_events(query.clone()).expect("replay").events,
        vec![event]
    );
    assert!(
        ipc.replay_events(EventReplayQuery {
            filters: vec![EventFilter::Input],
            ..query
        })
        .expect("ordinary replay")
        .events
        .is_empty()
    );
}
