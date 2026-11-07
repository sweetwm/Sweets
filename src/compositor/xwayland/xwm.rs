use std::{os::fd::AsFd, os::unix::net::UnixStream, time::Duration};

use calloop::{
    EventLoop, Interest, LoopHandle, Mode, PostAction, RegistrationToken, generic::Generic,
};
use smithay::{
    reexports::wayland_server::{Client, DisplayHandle},
    xwayland::X11Wm,
};

use super::State;

pub(super) fn start(
    handle: LoopHandle<'static, State>,
    display: &DisplayHandle,
    socket: UnixStream,
    client: Client,
) -> Result<(X11Wm, RegistrationToken), Box<dyn std::error::Error>> {
    // Own every XWM source so it can stop before the server's Wayland connection.
    let mut event_loop = EventLoop::<State>::try_new()?;
    let xwm = X11Wm::start_wm(event_loop.handle(), display, socket, client)?;
    let fd = event_loop.as_fd().try_clone_to_owned()?;
    let token = handle.insert_source(
        Generic::new(fd, Interest::READ, Mode::Level),
        move |_, _, state| {
            event_loop
                .dispatch(Duration::ZERO, state)
                .map_err(std::io::Error::other)?;
            Ok(PostAction::Continue)
        },
    )?;
    Ok((xwm, token))
}
