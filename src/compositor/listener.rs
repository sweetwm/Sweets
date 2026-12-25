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
    Interest, LoopHandle, Mode, PostAction, RegistrationToken,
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

    use calloop::EventLoop;

    use super::{RETRY_DELAY, register_listener};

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
}
