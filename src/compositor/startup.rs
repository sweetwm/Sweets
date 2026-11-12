use std::{
    collections::HashMap,
    ops::{Deref, DerefMut},
    os::fd::AsFd,
    sync::Arc,
};

use calloop::{Interest, Mode, PostAction, generic::Generic, timer::Timer};
use smithay::{reexports::wayland_server::Display, wayland::socket::ListeningSocketSource};
use tracing::{debug, info, warn};

use crate::{
    backend::{Backend, BackendMode, HeadlessBackend, NativeBackend, NestedBackend},
    capture::CaptureEngine,
    config::{ActiveConfig, ConfigWatcher, ReloadWorker},
    cursor::{CursorThemeState, CursorWorker},
    desktop::resolve_output_placements,
    ipc::IpcServer,
    notify::{ConfigErrorBarContent, NotifyResult, NotifyWorker},
    protocol::State,
    session::{ProcessLauncher, SessionManager},
};

use super::{
    ResultContext, Runtime, RuntimeData, native,
    signals::{self, Signal, Signals},
    xwayland::XWaylandRuntime,
};

struct StartupBackend {
    backend: Option<Backend>,
    native_sources: Option<native::NativeSourceTokens>,
    loop_handle: calloop::LoopHandle<'static, State>,
}

impl StartupBackend {
    fn new(
        backend: Backend,
        native_sources: Option<native::NativeSourceTokens>,
        loop_handle: calloop::LoopHandle<'static, State>,
    ) -> Self {
        Self {
            backend: Some(backend),
            native_sources,
            loop_handle,
        }
    }

    fn into_parts(mut self) -> (Backend, Option<native::NativeSourceTokens>) {
        let backend = self.backend.take().expect("startup backend is present");
        let native_sources = self.native_sources.take();
        (backend, native_sources)
    }
}

impl Deref for StartupBackend {
    type Target = Backend;

    fn deref(&self) -> &Self::Target {
        self.backend.as_ref().expect("startup backend is present")
    }
}

impl DerefMut for StartupBackend {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.backend.as_mut().expect("startup backend is present")
    }
}

impl Drop for StartupBackend {
    fn drop(&mut self) {
        let (Some(mut sources), Some(backend)) =
            (self.native_sources.take(), self.backend.as_mut())
        else {
            return;
        };
        let Some(backend) = backend.native_mut() else {
            return;
        };
        sources.remove_data_sources(&self.loop_handle, backend);
        backend.shutdown();
        sources.remove_session_source(&self.loop_handle);
    }
}

impl Runtime {
    pub(super) fn new(
        startup: &crate::config::StartupConfig,
        mode: BackendMode,
    ) -> Result<Self, super::RuntimeError> {
        let config = startup.config();
        let test_lid = crate::backend::test_lid::TestLid::from_env(mode == BackendMode::Native);
        // install signal delivery before workers inherit the process signal state
        let mut watched = vec![Signal::SIGINT, Signal::SIGTERM, Signal::SIGCHLD];
        if test_lid.is_some() {
            watched.extend([Signal::SIGUSR1, Signal::SIGUSR2]);
        }
        let signals = Signals::new(&watched).context("creating the process signal source")?;
        #[cfg(target_os = "freebsd")]
        warn!(
            "safe client process handles are unavailable on FreeBSD, force close and executable-based permission grants are refused"
        );
        let display = Display::new().context("creating the Wayland display")?;
        let mut event_loop = calloop::EventLoop::try_new().context("creating the event loop")?;
        let xwayland = XWaylandRuntime::start(
            &display.handle(),
            &mut event_loop,
            config.xwayland().enabled(),
        );
        let (cursor_worker, cursor_loader, cursor_results) =
            CursorWorker::start().context("starting the cursor theme worker")?;
        let (notify_worker, notify_loader, notify_results) =
            NotifyWorker::start().context("starting the notification overlay worker")?;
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
                    .insert_source(source, move |_, _, state: &mut State| {
                        state.explicit_sync_acquire_ready(wait_id, &client);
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

        let mut native_sources = None;
        let mut backend = match mode {
            BackendMode::Nested => {
                let (backend, events) = NestedBackend::new(
                    &display.handle(),
                    config.general().background().clone(),
                    startup.artwork().clone(),
                )
                .context("creating the nested backend")?;
                let mut backend = Backend::Nested(Box::new(backend));
                backend
                    .apply_monitor_rules(config.monitor_rules())
                    .context("applying nested monitor configuration")?;
                compositor.replace_output_overrides(
                    &backend.resolve_monitor_rules(config.monitor_rules()),
                );
                let mut outputs = backend.outputs();
                let (output, size) = outputs.pop().ok_or_else(|| {
                    super::RuntimeError::message(
                        "nested backend did not create its synthetic output",
                    )
                })?;
                compositor.set_monitor_identities(backend.connected_for_resolution());
                compositor.register_output(&display.handle(), output, size);
                compositor.sync_output_power_modes(&backend.output_power_states());
                backend.request_redraw();
                event_loop
                    .handle()
                    .insert_source(events, |event, _, state: &mut State| {
                        state.handle_winit_event(event);
                    })
                    .map_err(calloop::Error::from)
                    .context("registering the nested backend with the event loop")?;
                backend
            }
            BackendMode::Headless => {
                let specs = crate::backend::headless_output_specs()
                    .context("reading the headless output configuration")?;
                let mut backend = Backend::Headless(Box::new(
                    HeadlessBackend::new(
                        &specs,
                        config.general().background().clone(),
                        startup.artwork().clone(),
                    )
                    .context("creating the headless backend")?,
                ));
                let placements = backend
                    .resolve_output_placements(config.monitor_rules())
                    .context("resolving configured output positions")?;
                backend.apply_output_placements(&placements);
                compositor.replace_startup_focus_output(
                    backend.startup_focus_output(config.monitor_rules()),
                );
                backend
                    .apply_monitor_rules(config.monitor_rules())
                    .context("applying headless monitor configuration")?;
                compositor.replace_output_overrides(
                    &backend.resolve_monitor_rules(config.monitor_rules()),
                );
                compositor.set_monitor_identities(backend.connected_for_resolution());
                compositor.sync_outputs(&display.handle(), backend.outputs());
                compositor.sync_output_power_modes(&backend.output_power_states());
                backend.request_redraw();
                backend
            }
            BackendMode::Native => {
                let (mut backend, sources) = NativeBackend::new(
                    config.general().background().clone(),
                    startup.artwork().clone(),
                    config.monitor_rules(),
                    config.input(),
                    config.native(),
                )
                .context("creating the native backend foundation")?;
                let placements =
                    resolve_output_placements(backend.placement_inputs(), config.monitor_rules())
                        .context("resolving configured output positions")?;
                backend.apply_output_placements(&placements);
                compositor.replace_startup_focus_output(
                    backend.startup_focus_output(config.monitor_rules()),
                );
                compositor.replace_output_overrides(
                    &backend.resolve_monitor_rules(config.monitor_rules()),
                );
                compositor.set_monitor_identities(backend.connected_for_resolution());
                compositor.sync_outputs(&display.handle(), backend.outputs());
                compositor.sync_output_power_modes(&backend.output_power_states());
                native_sources = Some(native::install_sources(
                    &mut event_loop,
                    &mut backend,
                    sources,
                )?);
                Backend::Native(Box::new(backend))
            }
        };
        let shader_failures =
            backend.install_animation_shaders_best_effort(config.animation_shaders());
        if let Some(error) = shader_failures.first() {
            compositor.show_config_error(
                ConfigErrorBarContent::shader_error(error.path(), error),
                config.notify(),
            );
        }
        backend.log_policy_selector_resolutions(config.workspace_rules(), config.window_rules());
        compositor.place_pointer_at_startup();
        compositor.deferred_commits =
            crate::protocol::surface::deferred_commit::DeferredCommits::from_env(matches!(
                mode,
                BackendMode::Native
            ));
        compositor.test_lid = test_lid;
        crate::protocol::test_workspace::install(&event_loop.handle(), mode == BackendMode::Native)
            .context("installing synthetic workspace input")?;
        let mut backend = StartupBackend::new(backend, native_sources, event_loop.handle());
        compositor.advertise_shm_formats(backend.shm_formats());
        if let Some(feedback) = backend.dmabuf_feedback() {
            compositor.install_dmabuf_global(&feedback);
            info!("advertising DMA-BUF formats accepted by the active renderer");
        } else {
            warn!("DMA-BUF unavailable; clients can continue with shared-memory buffers");
        }
        if matches!(&*backend, Backend::Nested(_)) {
            info!("Linux DRM timeline explicit sync is disabled for the nested backend");
        }
        compositor.update_capture_dma_configs(backend.capture_dma_configs());
        let output_snapshot = backend
            .output_head_snapshots()
            .context("building initial output-management snapshot")?;
        compositor.sync_output_adaptive_sync(&output_snapshot);
        compositor.sync_output_render_deadlines(&output_snapshot, mode == BackendMode::Native);
        compositor.sync_gamma_outputs(&output_snapshot);
        compositor.sync_color_outputs(&output_snapshot);
        compositor.sync_output_management(output_snapshot);

        event_loop
            .handle()
            .insert_source(
                Generic::new(display_fd, Interest::READ, Mode::Level),
                |_, _, _state: &mut State| Ok(PostAction::Continue),
            )
            .map_err(calloop::Error::from)
            .context("registering the Wayland display with the event loop")?;

        let socket = ListeningSocketSource::new_auto()
            .context("creating an automatically named Wayland socket")?;
        let socket_name = socket.socket_name().to_os_string();
        let wayland_socket_token = event_loop
            .handle()
            .insert_source(socket, |stream, _, state| {
                let connection_data = state.new_connection_data(&stream);
                match state
                    .display_handle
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

        signals::install(signals, &event_loop.handle()).context("registering process signals")?;

        let session_timer = event_loop
            .handle()
            .insert_source(Timer::immediate(), |now, _, state| {
                state.handle_session_timer(now)
            })
            .map_err(calloop::Error::from)
            .context("registering session helper deadline")?;

        let (config_reloader, config_results) =
            ReloadWorker::start(mode.into()).context("starting the config reload worker")?;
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
                    state.apply_cursor_load_result(result);
                }
                calloop::channel::Event::Closed => {
                    warn!("cursor theme worker result channel closed");
                }
            })
            .map_err(calloop::Error::from)
            .context("registering cursor theme results")?;
        event_loop
            .handle()
            .insert_source(notify_results, |event, _, state| match event {
                calloop::channel::Event::Msg(NotifyResult::OverviewHints(result)) => {
                    state.apply_overview_hints(result);
                }
                calloop::channel::Event::Msg(NotifyResult::Overview(result)) => {
                    state.apply_overview_numbers(result);
                }
                calloop::channel::Event::Msg(NotifyResult::Tabs(result)) => {
                    state.apply_tab_text_result(result);
                }
                calloop::channel::Event::Msg(NotifyResult::ConfigError(result)) => {
                    state.apply_config_error_bar_result(result);
                }
                calloop::channel::Event::Msg(NotifyResult::Switcher(result)) => {
                    state.apply_switcher_result(result);
                }
                calloop::channel::Event::Msg(NotifyResult::ModeIndicator(result)) => {
                    state.apply_mode_indicator_result(result);
                }
                calloop::channel::Event::Msg(NotifyResult::QuitNotice(result)) => {
                    state.apply_quit_notice_result(result);
                }
                calloop::channel::Event::Msg(NotifyResult::LockNotice(result)) => {
                    state.apply_lock_notice_result(result);
                }
                calloop::channel::Event::Msg(NotifyResult::Bindings(result)) => {
                    state.apply_bindings_overlay_result(result);
                }
                calloop::channel::Event::Closed => {
                    warn!("notification overlay worker result channel closed");
                }
            })
            .map_err(calloop::Error::from)
            .context("registering notification overlay results")?;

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
        let (terminal_worker, terminal_results) = crate::session::terminal::TerminalWorker::start()
            .context("starting terminal selection worker")?;
        event_loop
            .handle()
            .insert_source(terminal_results, |event, _, state| match event {
                calloop::channel::Event::Msg(selected) => state.complete_terminal(selected),
                calloop::channel::Event::Closed => {
                    state.complete_terminal(None);
                    warn!("terminal selection worker result channel closed");
                }
            })
            .map_err(calloop::Error::from)
            .context("registering terminal selection results")?;
        let explicit_sync_device = backend.explicit_sync_device();
        compositor.sync_explicit_sync_device(explicit_sync_device);
        let (backend, native_sources) = backend.into_parts();
        let geometry_writer = compositor.start_remembered_geometry();
        compositor.install_runtime(RuntimeData {
            system_info: crate::system_info::local(),
            backend,
            capture_fences: Default::default(),
            capture_readbacks: Default::default(),
            snapshot_fences: Vec::new(),
            capture_engine: CaptureEngine::default(),
            processes,
            terminal_worker,
            pending_terminal: None,
            _cursor_worker: cursor_worker,
            _notify_worker: notify_worker,
            notify_loader,
            session,
            xwayland,
            active_config: ActiveConfig::from_startup(startup),
            gaming_mode: false,
            config_watcher,
            config_reloader,
            geometry_writer,
            pending_config_result: None,
            pending_actions: Default::default(),
            ipc,
            idle_timer: None,
            cursor_timer: None,
            cursor_inactivity_timer: None,
            binding_repeat_timer: None,
            binding_hold_timer: None,
            dnd_overview_timer: None,
            render_unfocused_timer: None,
            resize_transaction_timer: None,
            frame_timers: HashMap::new(),
            render_timers: HashMap::new(),
            commit_timing_timer: None,
            scratchpad_timer: None,
            session_timer: Some(session_timer),
            native_recovery: Default::default(),
            native_queue_retry_timer: None,
            native_sources,
            shutdown_requested: false,
            fatal_error: None,
        });
        // the backend is only reachable now, and an injected lid that starts
        // shut must reach the topology before the first frame
        compositor.refresh_panel_policy();
        Ok(Self {
            state: Some(compositor),
            display: Some(display),
            event_loop: Some(event_loop),
            wayland_socket_token: Some(wayland_socket_token),
            socket_name,
        })
    }
}
