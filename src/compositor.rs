use std::{error::Error, ffi::OsString, fmt, os::fd::AsFd, sync::Arc};

use calloop::{
    EventLoop, Interest, Mode, PostAction,
    generic::Generic,
    signals::{Signal, Signals},
};
use smithay::{reexports::wayland_server::Display, wayland::socket::ListeningSocketSource};
use tracing::{debug, info, warn};

use crate::protocol::State;

pub fn run() -> Result<(), RuntimeError> {
    Runtime::new()?.run()
}

struct Runtime {
    // Drop calloop sources first so the listening socket closes before clients
    // and the Wayland display are torn down.
    event_loop: EventLoop<'static, RuntimeState>,
    state: RuntimeState,
    socket_name: OsString,
}

impl Runtime {
    fn new() -> Result<Self, RuntimeError> {
        let display = Display::new().context("creating the Wayland display")?;
        let compositor = State::new(&display.handle());
        let display_fd = display
            .as_fd()
            .try_clone_to_owned()
            .context("cloning the Wayland display poll descriptor")?;
        let event_loop = EventLoop::try_new().context("creating the event loop")?;
        let socket = ListeningSocketSource::new_auto()
            .context("creating an automatically named Wayland socket")?;
        let socket_name = socket.socket_name().to_os_string();

        event_loop
            .handle()
            .insert_source(
                Generic::new(display_fd, Interest::READ, Mode::Level),
                |_, _, _state: &mut RuntimeState| Ok(PostAction::Continue),
            )
            .map_err(calloop::Error::from)
            .context("registering the Wayland display with the event loop")?;

        event_loop
            .handle()
            .insert_source(socket, |stream, _, state| {
                let connection_data = state.compositor.new_connection_data();
                match state
                    .display
                    .handle()
                    .insert_client(stream, Arc::new(connection_data))
                {
                    Ok(_) => {
                        debug!("accepted Wayland client");
                    }
                    Err(error) => {
                        warn!(%error, "failed to register Wayland client");
                    }
                }
            })
            .map_err(calloop::Error::from)
            .context("registering the Wayland listening socket")?;

        let signals = Signals::new(&[Signal::SIGINT, Signal::SIGTERM])
            .context("creating the shutdown signal source")?;
        event_loop
            .handle()
            .insert_source(signals, |event, _, state| {
                state.request_shutdown(event.signal());
            })
            .map_err(calloop::Error::from)
            .context("registering shutdown signals")?;

        Ok(Self {
            event_loop,
            state: RuntimeState {
                display,
                compositor,
                shutdown_signal: None,
            },
            socket_name,
        })
    }

    fn run(mut self) -> Result<(), RuntimeError> {
        info!(
            socket = %self.socket_name.to_string_lossy(),
            "Wayland socket ready"
        );
        info!("starting Wayland event loop");

        while self.state.shutdown_signal.is_none() {
            self.event_loop
                .dispatch(None, &mut self.state)
                .context("dispatching the event loop")?;
            self.state.dispatch_and_flush()?;
        }

        info!("stopping Wayland event loop");
        Ok(())
    }
}

struct RuntimeState {
    display: Display<State>,
    compositor: State,
    shutdown_signal: Option<Signal>,
}

impl RuntimeState {
    fn request_shutdown(&mut self, signal: Signal) {
        if self.shutdown_signal.is_none() {
            self.shutdown_signal = Some(signal);
            info!(signal = ?signal, "received shutdown signal");
        }
    }

    fn dispatch_and_flush(&mut self) -> Result<(), RuntimeError> {
        self.display
            .dispatch_clients(&mut self.compositor)
            .context("dispatching Wayland clients")?;
        self.compositor.prune_disconnected_surfaces();
        self.display
            .flush_clients()
            .context("flushing Wayland clients")
    }
}

#[derive(Debug)]
pub struct RuntimeError {
    operation: &'static str,
    source: Box<dyn Error>,
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.operation, self.source)
    }
}

impl Error for RuntimeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.source.as_ref())
    }
}

trait ResultContext<T> {
    fn context(self, operation: &'static str) -> Result<T, RuntimeError>;
}

impl<T, E> ResultContext<T> for Result<T, E>
where
    E: Error + 'static,
{
    fn context(self, operation: &'static str) -> Result<T, RuntimeError> {
        self.map_err(|source| RuntimeError {
            operation,
            source: Box::new(source),
        })
    }
}
