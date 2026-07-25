use std::{
    collections::VecDeque, error::Error, ffi::OsString, fmt, os::fd::AsFd, sync::Arc, time::Instant,
};

use calloop::{
    EventLoop, Interest, Mode, PostAction,
    generic::Generic,
    signals::{Signal, Signals},
};
use smithay::{
    backend::winit::WinitEvent, reexports::wayland_server::Display,
    wayland::socket::ListeningSocketSource,
};
use tracing::{debug, error, info, warn};

use crate::{backend::NestedBackend, input, protocol::State, session::ProcessLauncher};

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
        let mut compositor =
            State::new(&display.handle()).context("creating compositor protocol state")?;
        let display_fd = display
            .as_fd()
            .try_clone_to_owned()
            .context("cloning the Wayland display poll descriptor")?;
        let event_loop = EventLoop::try_new().context("creating the event loop")?;
        let (backend, winit_events) =
            NestedBackend::new(&display.handle()).context("creating the nested backend")?;
        compositor.register_output(
            &display.handle(),
            backend.output().clone(),
            backend.logical_size(),
        );
        backend.request_redraw();
        let socket = ListeningSocketSource::new_auto()
            .context("creating an automatically named Wayland socket")?;
        let socket_name = socket.socket_name().to_os_string();

        event_loop
            .handle()
            .insert_source(winit_events, |event, _, state: &mut RuntimeState| {
                state.handle_winit_event(event);
            })
            .map_err(calloop::Error::from)
            .context("registering the nested backend with the event loop")?;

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

        let signals = Signals::new(&[Signal::SIGINT, Signal::SIGTERM, Signal::SIGCHLD])
            .context("creating the shutdown signal source")?;
        event_loop
            .handle()
            .insert_source(signals, |event, _, state| {
                state.handle_signal(event.signal());
            })
            .map_err(calloop::Error::from)
            .context("registering shutdown signals")?;

        Ok(Self {
            event_loop,
            state: RuntimeState {
                display,
                compositor,
                backend,
                processes: ProcessLauncher::new(socket_name.clone()),
                pending_actions: VecDeque::new(),
                shutdown_requested: false,
                fatal_error: None,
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

        while !self.state.shutdown_requested && self.state.fatal_error.is_none() {
            self.event_loop
                .dispatch(None, &mut self.state)
                .context("dispatching the event loop")?;
            self.state.process_pending_actions();
            self.state.dispatch_and_flush()?;
        }

        self.state.processes.reap_finished();
        info!("stopping Wayland event loop");
        match self.state.fatal_error.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

struct RuntimeState {
    // Drop the graphics backend before protocol state and the Wayland display.
    backend: NestedBackend,
    compositor: State,
    display: Display<State>,
    processes: ProcessLauncher,
    pending_actions: VecDeque<QueuedAction>,
    shutdown_requested: bool,
    fatal_error: Option<RuntimeError>,
}

impl RuntimeState {
    fn handle_signal(&mut self, signal: Signal) {
        if signal == Signal::SIGCHLD {
            self.processes.reap_finished();
            return;
        }

        if !self.shutdown_requested {
            self.shutdown_requested = true;
            info!(signal = ?signal, "received shutdown signal");
        }
    }

    fn handle_winit_event(&mut self, event: WinitEvent) {
        match event {
            WinitEvent::Resized { size, .. } if size.w > 0 && size.h > 0 => {
                self.backend.resize(size);
                self.compositor.resize_output((size.w, size.h).into());
                self.backend.request_redraw();
                debug!(?size, "resized nested output");
            }
            WinitEvent::Input(event) => {
                if let Some(action) = input::handle_event(&mut self.compositor, event) {
                    self.pending_actions.push_back(QueuedAction {
                        action,
                        requested_at: Instant::now(),
                    });
                }
            }
            WinitEvent::Resized { .. } | WinitEvent::Focus(_) => {}
            WinitEvent::Redraw => {
                if let Err(error) = self.render_nested_output() {
                    error!(%error, "nested output rendering failed");
                    self.fatal_error = Some(error);
                }
            }
            WinitEvent::CloseRequested => {
                info!("nested window requested shutdown");
                self.shutdown_requested = true;
            }
        }
    }

    fn process_pending_actions(&mut self) {
        while let Some(queued) = self.pending_actions.pop_front() {
            match queued.action {
                input::Action::LaunchTerminal => {
                    self.processes
                        .launch_terminal(queued.requested_at.elapsed());
                }
                input::Action::Quit => {
                    info!("quit shortcut requested compositor shutdown");
                    self.shutdown_requested = true;
                    self.pending_actions.clear();
                    break;
                }
            }
        }
    }

    fn render_nested_output(&mut self) -> Result<(), RuntimeError> {
        self.backend
            .render(self.compositor.render_surfaces())
            .context("rendering the nested output")?;
        self.compositor
            .send_frame_callbacks(self.backend.output(), self.backend.elapsed());
        Ok(())
    }

    fn dispatch_and_flush(&mut self) -> Result<(), RuntimeError> {
        self.display
            .dispatch_clients(&mut self.compositor)
            .context("dispatching Wayland clients")?;
        self.compositor.prune_disconnected_surfaces();
        if self.compositor.take_redraw_requested() {
            self.backend.request_redraw();
        }
        self.display
            .flush_clients()
            .context("flushing Wayland clients")
    }
}

struct QueuedAction {
    action: input::Action,
    requested_at: Instant,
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
