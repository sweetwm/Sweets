use std::{collections::HashMap, os::fd::AsFd, sync::Arc};

use calloop::{
    Interest, Mode, PostAction,
    generic::Generic,
    signals::{Signal, Signals},
    timer::Timer,
};
use smithay::{reexports::wayland_server::Display, wayland::socket::ListeningSocketSource};
use tracing::{debug, info, warn};

use crate::{
    backend::{Backend, BackendMode, NativeBackend, NestedBackend},
    capture::CaptureEngine,
    config::{ActiveConfig, ConfigWatcher, ReloadWorker},
    cursor::{CursorThemeState, CursorWorker},
    desktop::resolve_output_placements,
    ipc::IpcServer,
    notify::{ConfigErrorBarContent, ConfigErrorBarWorker},
    protocol::State,
    session::{ProcessLauncher, SessionManager},
};

use super::{ResultContext, Runtime, RuntimeState, native, xwayland::XWaylandRuntime};

impl Runtime {
    pub(super) fn new(startup: &crate::config::StartupConfig) -> Result<Self, super::RuntimeError> {
        let config = startup.config();
        // Block process signals before any worker or backend may create a
        // thread. Otherwise SIGCHLD can bypass signalfd on an unblocked thread
        // and completed session helpers remain unreaped until their timeout.
        let signals = Signals::new(&[Signal::SIGINT, Signal::SIGTERM, Signal::SIGCHLD])
            .context("creating the process signal source")?;
        let mode = BackendMode::from_env().context("selecting the compositor backend")?;
        let display = Display::new().context("creating the Wayland display")?;
        let mut event_loop = calloop::EventLoop::try_new().context("creating the event loop")?;
        let xwayland = XWaylandRuntime::start(
            &display.handle(),
            &mut event_loop,
            config.xwayland().enabled(),
        );
        let (cursor_worker, cursor_loader, cursor_results) =
            CursorWorker::start().context("starting the cursor theme worker")?;
        let (config_error_bar_worker, config_error_bar_loader, config_error_bar_results) =
            ConfigErrorBarWorker::start().context("starting the config-error bar worker")?;
        let cursor_theme = CursorThemeState::new(config.cursor(), cursor_loader);
        let mut compositor = State::new(
            &display.handle(),
            config,
            cursor_theme,
            xwayland.wayland_client(),
        )
        .context("creating compositor protocol state")?;
        if let Some(error) = startup.error() {
            compositor.show_config_error(
                ConfigErrorBarContent::from_config_error(error),
                config.notify(),
            );
        }
        let explicit_sync_handle = event_loop.handle();
        let explicit_sync_cancel_handle = explicit_sync_handle.clone();
        compositor.set_explicit_sync_event_loop(
            move |source, client, wait_id| {
                explicit_sync_handle
                    .insert_source(source, move |_, _, state: &mut RuntimeState| {
                        state
                            .compositor
                            .explicit_sync_acquire_ready(wait_id, &client);
                        Ok(())
                    })
                    .map_err(|error| error.to_string())
            },
            move |registration| {
                explicit_sync_cancel_handle.remove(registration);
            },
        );
        let display_fd = display
            .as_fd()
            .try_clone_to_owned()
            .context("cloning the Wayland display poll descriptor")?;

        let mut backend = match mode {
            BackendMode::Nested => {
                let (backend, events) =
                    NestedBackend::new(&display.handle(), config.general().background().as_f32())
                        .context("creating the nested backend")?;
                let mut backend = Backend::Nested(Box::new(backend));
                backend
                    .apply_monitor_rules(config.monitor_rules())
                    .context("applying nested monitor configuration")?;
                let mut outputs = backend.outputs();
                let (output, size) = outputs.pop().ok_or_else(|| {
                    super::RuntimeError::message(
                        "nested backend did not create its synthetic output",
                    )
                })?;
                compositor.register_output(&display.handle(), output, size);
                compositor.sync_output_power_modes(&backend.output_power_states());
                backend.request_redraw();
                event_loop
                    .handle()
                    .insert_source(events, |event, _, state: &mut RuntimeState| {
                        state.handle_winit_event(event);
                    })
                    .map_err(calloop::Error::from)
                    .context("registering the nested backend with the event loop")?;
                backend
            }
            BackendMode::Native => {
                let (mut backend, sources) = NativeBackend::new(
                    config.general().background().as_f32(),
                    config.monitor_rules(),
                    config.input(),
                )
                .context("creating the native backend foundation")?;
                let placements =
                    resolve_output_placements(backend.placement_inputs(), config.monitor_rules())
                        .context("resolving configured output positions")?;
                backend.apply_output_placements(&placements);
                compositor.sync_outputs(&display.handle(), backend.outputs());
                compositor.sync_output_power_modes(&backend.output_power_states());
                native::install_sources(&mut event_loop, &mut backend, sources)?;
                Backend::Native(Box::new(backend))
            }
        };
        if let Some(feedback) = backend.dmabuf_feedback() {
            compositor.install_dmabuf_global(&feedback);
            info!("advertising DMA-BUF formats accepted by the active renderer");
        } else {
            warn!("DMA-BUF unavailable; clients can continue with shared-memory buffers");
        }
        let explicit_sync_device = backend.explicit_sync_device();
        compositor.sync_explicit_sync_device(explicit_sync_device);
        if matches!(backend, Backend::Nested(_)) {
            info!("Linux DRM timeline explicit sync is disabled for the nested backend");
        }
        compositor.update_capture_dma_configs(backend.capture_dma_configs());
        let output_snapshot = backend
            .output_head_snapshots()
            .context("building initial output-management snapshot")?;
        compositor.sync_output_adaptive_sync(&output_snapshot);
        compositor.sync_gamma_outputs(&output_snapshot);
        compositor.sync_output_management(output_snapshot);

        event_loop
            .handle()
            .insert_source(
                Generic::new(display_fd, Interest::READ, Mode::Level),
                |_, _, _state: &mut RuntimeState| Ok(PostAction::Continue),
            )
            .map_err(calloop::Error::from)
            .context("registering the Wayland display with the event loop")?;

        let socket = ListeningSocketSource::new_auto()
            .context("creating an automatically named Wayland socket")?;
        let socket_name = socket.socket_name().to_os_string();
        let wayland_socket_token = event_loop
            .handle()
            .insert_source(socket, |stream, _, state| {
                let connection_data = state.compositor.new_connection_data();
                match state
                    .display
                    .handle()
                    .insert_client(stream, Arc::new(connection_data))
                {
                    Ok(_) => debug!("accepted Wayland client"),
                    Err(error) => warn!(%error, "failed to register Wayland client"),
                }
            })
            .map_err(calloop::Error::from)
            .context("registering the Wayland listening socket")?;

        let ipc = match IpcServer::start(&event_loop.handle(), &socket_name) {
            Ok(ipc) => {
                info!(
                    path = %ipc
                        .socket_path()
                        .map(|path| path.display().to_string())
                        .unwrap_or_default(),
                    "Sweets IPC socket ready"
                );
                ipc
            }
            Err(error) => {
                warn!(%error, "IPC disabled because its trust boundary could not be established");
                IpcServer::disabled()
            }
        };

        event_loop
            .handle()
            .insert_source(signals, |event, _, state| {
                state.handle_signal(event.signal());
            })
            .map_err(calloop::Error::from)
            .context("registering process signals")?;

        let session_timer = event_loop
            .handle()
            .insert_source(Timer::immediate(), |now, _, state| {
                state.handle_session_timer(now)
            })
            .map_err(calloop::Error::from)
            .context("registering session helper deadline")?;

        let (config_reloader, config_results) =
            ReloadWorker::start().context("starting the config reload worker")?;
        event_loop
            .handle()
            .insert_source(config_results, |event, _, state| match event {
                calloop::channel::Event::Msg(result) => {
                    state.queue_config_reload_result(result);
                }
                calloop::channel::Event::Closed => {
                    warn!("config reload worker result channel closed");
                }
            })
            .map_err(calloop::Error::from)
            .context("registering config reload results")?;
        let config_watcher = match ConfigWatcher::start(
            startup.watch_paths(),
            startup.retry_paths(),
        ) {
            Ok((watcher, events)) => {
                event_loop
                    .handle()
                    .insert_source(events, |event, _, state| match event {
                        calloop::channel::Event::Msg(event) => {
                            state.handle_config_watch_event(event);
                        }
                        calloop::channel::Event::Closed => {
                            warn!("config watcher event channel closed");
                        }
                    })
                    .map_err(calloop::Error::from)
                    .context("registering automatic config reload events")?;
                watcher
            }
            Err(error) => {
                warn!(%error, "automatic config reload disabled; manual reload remains available");
                ConfigWatcher::disabled()
            }
        };
        event_loop
            .handle()
            .insert_source(cursor_results, |event, _, state| match event {
                calloop::channel::Event::Msg(result) => {
                    state.compositor.apply_cursor_load_result(result);
                }
                calloop::channel::Event::Closed => {
                    warn!("cursor theme worker result channel closed");
                }
            })
            .map_err(calloop::Error::from)
            .context("registering cursor theme results")?;
        event_loop
            .handle()
            .insert_source(config_error_bar_results, |event, _, state| match event {
                calloop::channel::Event::Msg(result) => {
                    state.compositor.apply_config_error_bar_result(result);
                }
                calloop::channel::Event::Closed => {
                    warn!("config-error bar worker result channel closed");
                }
            })
            .map_err(calloop::Error::from)
            .context("registering config-error bar results")?;

        info!(backend = backend.name(), "selected compositor backend");
        let native_backend = matches!(mode, BackendMode::Native);
        let x11_display = xwayland.display_environment();
        let session =
            SessionManager::new(native_backend, &socket_name, config, x11_display.is_some());
        let mut processes = ProcessLauncher::new_with_ipc(
            socket_name.clone(),
            ipc.socket_path(),
            config.environment(),
            config.cursor(),
            x11_display,
        );
        processes.retain_managed_environment(session.tracked_environment());
        let mut xwm_seat_state = smithay::input::SeatState::new();
        let mut xwm_dnd_seat = xwm_seat_state.new_seat("sweets-xdnd");
        let xwm_dnd_pointer = xwm_dnd_seat.add_pointer();
        Ok(Self {
            state: RuntimeState {
                display,
                compositor,
                backend,
                capture: CaptureEngine::default(),
                processes,
                _cursor_worker: cursor_worker,
                _config_error_bar_worker: config_error_bar_worker,
                config_error_bar_loader,
                session,
                xwayland,
                xwm_seat_state,
                xwm_dnd_pointer,
                xwm_pressed_buttons: Vec::new(),
                xwm_buttons_blocked: false,
                active_config: ActiveConfig::from_startup(startup),
                config_watcher,
                config_reloader,
                pending_config_result: None,
                pending_actions: Default::default(),
                ipc,
                idle_timer: None,
                cursor_timer: None,
                resize_transaction_timer: None,
                frame_timers: HashMap::new(),
                commit_timing_timer: None,
                session_timer: Some(session_timer),
                native_recovery: Default::default(),
                native_queue_retry_timer: None,
                shutdown_requested: false,
                fatal_error: None,
            },
            event_loop,
            wayland_socket_token,
            socket_name,
        })
    }
}
