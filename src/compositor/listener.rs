use std::{
    cell::Cell,
    io,
    os::{
        fd::AsFd,
        unix::net::{UnixListener, UnixStream},
    },
    rc::Rc,
    time::Duration,
};

use calloop::{
    EventSource, Interest, LoopHandle, Mode, Poll, PostAction, Readiness, RegistrationToken, Token,
    TokenFactory,
    generic::Generic,
    timer::{TimeoutAction, Timer},
};
use tracing::warn;

const MAX_ACCEPTS_PER_WAKE: usize = 8;
const RETRY_DELAY: Duration = Duration::from_millis(250);

/// the next waiting connection of a nonblocking listener, `None` when there is none
pub(crate) fn accept_unix(listener: &UnixListener) -> io::Result<Option<UnixStream>> {
    match listener.accept() {
        Ok((stream, _)) => Ok(Some(stream)),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(error) => Err(error),
    }
}

/// fails while the descriptors one Wayland client needs are not free, so that it keeps waiting
/// to be accepted. Those are its socket, its process, and a copy of the socket for each of
/// `insert_client` and `libwayland`
pub(super) fn client_room() -> io::Result<()> {
    let _four = (UnixStream::pair()?, UnixStream::pair()?);
    Ok(())
}

/// hands every client of a nonblocking listening socket to `client`.
/// A refused accept leaves its connection waiting and the socket readable, so the
/// listener is paused and retried; an error must never reach the event loop and end it
pub(crate) fn register_listener<L: AsFd + 'static, D: 'static>(
    handle: &LoopHandle<'static, D>,
    name: &'static str,
    listener: L,
    mut accept: impl FnMut(&L) -> io::Result<Option<UnixStream>> + 'static,
    mut client: impl FnMut(UnixStream, &mut D) + 'static,
) -> calloop::Result<RegistrationToken> {
    let own_token = Rc::new(Cell::new(None));
    let retry_token = Rc::clone(&own_token);
    let retry_handle = handle.clone();
    let mut failing = false;
    let token = handle.insert_source(
        Generic::new(listener, Interest::READ, Mode::Level),
        move |_, listener, data| {
            for _ in 0..MAX_ACCEPTS_PER_WAKE {
                match accept(listener) {
                    Ok(Some(stream)) => {
                        failing = false;
                        client(stream, data);
                    }
                    Ok(None) => break,
                    Err(error) if error.kind() == io::ErrorKind::ConnectionAborted => {}
                    Err(error) => {
                        if !failing {
                            warn!(socket = name, %error, "cannot accept clients, retrying");
                            failing = true;
                        }
                        return Ok(pause(&retry_handle, retry_token.get()));
                    }
                }
            }
            Ok(PostAction::Continue)
        },
    )?;
    own_token.set(Some(token));
    Ok(token)
}

/// hands every client of a listener with its own event source to `client`, which for a
/// security context is Smithay's. Its accept errors pause it as in `register_listener`.
/// `slot` is released with the listener
pub(super) fn register_listener_source<S, D: 'static>(
    handle: &LoopHandle<'static, D>,
    name: &'static str,
    source: S,
    slot: Rc<()>,
    mut client: impl FnMut(UnixStream, &mut D) + 'static,
) -> calloop::Result<()>
where
    S: EventSource<Event = UnixStream, Metadata = (), Ret = (), Error = io::Error> + 'static,
{
    let own_token = Rc::new(Cell::new(None));
    let retry_token = Rc::clone(&own_token);
    // the loop owns this listener until it closes, so a strong handle would keep both alive
    let retry_handle = handle.downgrade();
    let mut failing = false;
    let source = ListenerSource {
        source,
        _slot: slot,
    };
    let token = handle.insert_source(source, move |accepted, _, data| match accepted {
        Ok(stream) => {
            failing = false;
            client(stream, data);
        }
        Err(error) => {
            if !failing {
                warn!(socket = name, %error, "cannot accept clients, retrying");
                failing = true;
            }
            if let (Some(handle), Some(token)) = (retry_handle.upgrade(), retry_token.get()) {
                pause_after_events(&handle, token);
            }
        }
    })?;
    own_token.set(Some(token));
    Ok(())
}

struct ListenerSource<S> {
    source: S,
    _slot: Rc<()>,
}

impl<S> EventSource for ListenerSource<S>
where
    S: EventSource<Event = UnixStream, Metadata = (), Ret = (), Error = io::Error>,
{
    type Event = io::Result<UnixStream>;
    type Metadata = ();
    type Ret = ();
    type Error = io::Error;

    fn process_events<F>(
        &mut self,
        readiness: Readiness,
        token: Token,
        mut callback: F,
    ) -> io::Result<PostAction>
    where
        F: FnMut(Self::Event, &mut ()),
    {
        // a closing event skipped here is level-triggered and comes back after the pause
        if let Err(error) = client_room() {
            callback(Err(error), &mut ());
            return Ok(PostAction::Continue);
        }
        let mut accepted = false;
        let action = self.source.process_events(readiness, token, |stream, ()| {
            accepted = true;
            callback(Ok(stream), &mut ());
        });
        let refused = match action {
            // a listening socket its creator shut down stays readable with nobody waiting
            Ok(PostAction::Continue) if !accepted => io::ErrorKind::WouldBlock.into(),
            Ok(action) => return Ok(action),
            Err(error) => error,
        };
        callback(Err(refused), &mut ());
        Ok(PostAction::Continue)
    }

    fn register(&mut self, poll: &mut Poll, tokens: &mut TokenFactory) -> calloop::Result<()> {
        self.source.register(poll, tokens)
    }

    fn reregister(&mut self, poll: &mut Poll, tokens: &mut TokenFactory) -> calloop::Result<()> {
        self.source.reregister(poll, tokens)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.source.unregister(poll)
    }
}

/// the same wake can also carry the source's own closing event. Disabling the source at
/// once would lose that event and disable it a second time, so this waits for both
fn pause_after_events<D: 'static>(handle: &LoopHandle<'static, D>, listener: RegistrationToken) {
    let idle_handle = handle.clone();
    handle.insert_idle(move |_| {
        // an invalid token means the listener has closed
        if idle_handle.disable(&listener).is_ok()
            && matches!(pause(&idle_handle, Some(listener)), PostAction::Continue)
        {
            let _ = idle_handle.enable(&listener);
        }
    });
}

fn pause<D: 'static>(
    handle: &LoopHandle<'static, D>,
    listener: Option<RegistrationToken>,
) -> PostAction {
    let Some(listener) = listener else {
        return PostAction::Continue;
    };
    let retry_handle = handle.clone();
    let timer = handle.insert_source(Timer::from_duration(RETRY_DELAY), move |_, _, _| {
        match retry_handle.enable(&listener) {
            // an invalid token means shutdown has removed the listener
            Ok(()) | Err(calloop::Error::InvalidToken) => TimeoutAction::Drop,
            Err(_) => TimeoutAction::ToDuration(RETRY_DELAY),
        }
    });
    if timer.is_ok() {
        PostAction::Disable
    } else {
        PostAction::Continue
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        io::{self, Read, Write},
        os::unix::net::UnixStream,
        rc::Rc,
        time::{Duration, Instant},
    };

    use calloop::{
        EventLoop, EventSource, Interest, Mode, Poll, PostAction, Readiness, Token, TokenFactory,
        generic::Generic,
    };

    use super::{RETRY_DELAY, register_listener, register_listener_source};

    #[test]
    fn a_failing_accept_pauses_the_listener_and_then_serves_the_waiting_client() {
        // one unread byte stands for one waiting client
        let (mut client, socket) = UnixStream::pair().expect("socket pair");
        client.write_all(b"c").expect("waiting client");
        socket.set_nonblocking(true).expect("nonblocking");
        let mut event_loop = EventLoop::<usize>::try_new().expect("event loop");
        let exhausted = Rc::new(Cell::new(true));
        let attempts = Rc::new(Cell::new(0));
        let (full, tries) = (Rc::clone(&exhausted), Rc::clone(&attempts));
        register_listener(
            &event_loop.handle(),
            "test",
            socket,
            move |mut socket: &UnixStream| {
                tries.set(tries.get() + 1);
                if full.get() {
                    return Err(io::Error::from_raw_os_error(
                        nix::errno::Errno::EMFILE as i32,
                    ));
                }
                match socket.read_exact(&mut [0]) {
                    Ok(_) => socket.try_clone().map(Some),
                    Err(_) => Ok(None),
                }
            },
            |_, served| *served += 1,
        )
        .expect("registered listener");

        let mut served = 0;
        let mut run = |served: &mut usize, time: Duration| {
            let end = Instant::now() + time;
            while Instant::now() < end {
                event_loop
                    .dispatch(end.saturating_duration_since(Instant::now()), served)
                    .expect("an accept error must not end the event loop");
            }
        };
        run(&mut served, RETRY_DELAY * 5 / 2);
        assert_eq!(served, 0);
        assert!((1..=3).contains(&attempts.get()), "{}", attempts.get());

        exhausted.set(false);
        run(&mut served, RETRY_DELAY * 2);
        assert_eq!(served, 1);
    }

    #[derive(Clone, Copy)]
    enum Answer {
        Fail,
        Nothing,
        Client,
    }

    /// stands in for Smithay's source, which cannot be built here: `socket` stays readable
    /// and `close` ends the source when its peer is dropped
    struct Source {
        socket: Generic<UnixStream>,
        close: Generic<UnixStream>,
        answer: Rc<Cell<Answer>>,
        wakes: Rc<Cell<usize>>,
    }

    impl EventSource for Source {
        type Event = UnixStream;
        type Metadata = ();
        type Ret = ();
        type Error = io::Error;

        fn process_events<F: FnMut(UnixStream, &mut ())>(
            &mut self,
            readiness: Readiness,
            token: Token,
            mut callback: F,
        ) -> io::Result<PostAction> {
            let Self { answer, wakes, .. } = self;
            self.socket.process_events(readiness, token, |_, _| {
                wakes.set(wakes.get() + 1);
                match answer.get() {
                    Answer::Fail => Err(io::Error::from_raw_os_error(
                        nix::errno::Errno::EMFILE as i32,
                    )),
                    Answer::Nothing => Ok(PostAction::Continue),
                    Answer::Client => {
                        callback(UnixStream::pair()?.0, &mut ());
                        answer.set(Answer::Nothing);
                        Ok(PostAction::Continue)
                    }
                }
            })?;
            self.close
                .process_events(readiness, token, |_, _| Ok(PostAction::Remove))
        }

        fn register(&mut self, poll: &mut Poll, tokens: &mut TokenFactory) -> calloop::Result<()> {
            self.socket.register(poll, tokens)?;
            self.close.register(poll, tokens)
        }

        fn reregister(
            &mut self,
            poll: &mut Poll,
            tokens: &mut TokenFactory,
        ) -> calloop::Result<()> {
            self.socket.reregister(poll, tokens)?;
            self.close.reregister(poll, tokens)
        }

        fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
            self.socket.unregister(poll)?;
            self.close.unregister(poll)
        }
    }

    #[test]
    fn a_listener_source_survives_errors_and_gives_its_slot_back_when_it_closes() {
        let (mut peer, socket) = UnixStream::pair().expect("socket pair");
        peer.write_all(b"c").expect("readable socket");
        let (close_peer, close) = UnixStream::pair().expect("closing pair");
        let mut event_loop = EventLoop::<usize>::try_new().expect("event loop");
        let (answer, wakes) = (Rc::new(Cell::new(Answer::Fail)), Rc::new(Cell::new(0)));
        let slots = Rc::new(());
        register_listener_source(
            &event_loop.handle(),
            "test",
            Source {
                socket: Generic::new(socket, Interest::READ, Mode::Level),
                close: Generic::new(close, Interest::READ, Mode::Level),
                answer: Rc::clone(&answer),
                wakes: Rc::clone(&wakes),
            },
            Rc::clone(&slots),
            |_, served| *served += 1,
        )
        .expect("registered listener");

        let mut served = 0;
        let mut run = |served: &mut usize| {
            wakes.set(0);
            let end = Instant::now() + RETRY_DELAY * 5 / 2;
            while Instant::now() < end {
                event_loop
                    .dispatch(end.saturating_duration_since(Instant::now()), served)
                    .expect("an accept error must not end the event loop");
            }
            wakes.get()
        };
        // out of descriptors, then a socket that stays readable with nobody waiting
        for quiet in [Answer::Fail, Answer::Nothing] {
            answer.set(quiet);
            let wakes = run(&mut served);
            assert!((1..=3).contains(&wakes), "{wakes}");
        }
        assert_eq!((served, Rc::strong_count(&slots)), (0, 2));

        answer.set(Answer::Client);
        run(&mut served);
        assert_eq!(served, 1);

        // the paused listener is enabled again with both sockets ready
        drop(close_peer);
        run(&mut served);
        assert_eq!(Rc::strong_count(&slots), 1);
    }
}
