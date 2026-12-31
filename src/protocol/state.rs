use smithay::backend::input::InputTime;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use smithay::{
    desktop::{PopupManager, PopupUngrabStrategy},
    input::{
        SeatState,
        keyboard::{Error as KeyboardError, KeyboardHandle, XkbConfig},
    },
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::WmCapabilities,
        wayland_server::{DisplayHandle, protocol::wl_surface::WlSurface},
    },
    utils::{ClockSource, IsAlive, SERIAL_COUNTER},
    wayland::{
        alpha_modifier::AlphaModifierState,
        commit_timing::CommitTimingManagerState,
        compositor::CompositorState as SmithayCompositorState,
        cursor_shape::CursorShapeManagerState,
        dmabuf::DmabufState,
        fifo::FifoManagerState,
        fixes::FixesState,
        fractional_scale::FractionalScaleManagerState,
        keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitState,
        output::OutputManagerState,
        pointer_constraints::PointerConstraintsState,
        pointer_gestures::PointerGesturesState,
        pointer_warp::PointerWarpManager,
        presentation::PresentationState,
        relative_pointer::RelativePointerManagerState,
        security_context::SecurityContextState,
        selection::{
            data_device::DataDeviceState,
            ext_data_control::DataControlState as ExtDataControlState,
            primary_selection::PrimarySelectionState,
            wlr_data_control::DataControlState as WlrDataControlState,
        },
        shell::wlr_layer::WlrLayerShellState,
        shell::xdg::{XdgShellState, decoration::XdgDecorationState, dialog::XdgDialogState},
        single_pixel_buffer::SinglePixelBufferState,
        viewporter::ViewporterState,
        xdg_activation::XdgActivationState,
        xdg_system_bell::XdgSystemBellState,
    },
};

use crate::{
    cursor::CursorThemeState,
    input::InputState,
    shell::{LayerScene, ShellState},
};

use super::{
    State, capture, dnd, foreign_toplevel, gamma_control, idle, input_method, output_frame,
    output_management, output_power, pointer_extensions, security, session_lock, virtual_keyboard,
    virtual_pointer, workspace, xdg_foreign::XdgForeignState,
};

/// the close animation a session can actually run, or `None` when none can
fn layer_close_animation(
    animations: sweets_config::AnimationsConfig,
) -> Option<sweets_config::LayerAnimationSpec> {
    let spec = animations.layer_close();
    (animations.enabled() && spec.enabled() && !spec.duration().is_zero()).then_some(spec)
}

impl State {
    pub(crate) fn animation_profile_enabled(&self) -> bool {
        self.animation_profiler.enabled()
    }

    pub(crate) fn record_animation_profile(
        &mut self,
        output_name: &str,
        submitted: bool,
        fallbacks: u64,
        resources: Option<crate::rendering::AnimationSnapshotStats>,
    ) {
        if !self.animation_profiler.enabled() {
            return;
        }
        // the shell owns every family that can hold the presentation; the
        // layer scene owns the one that cannot, so its members join here where
        // both are reachable
        let mut activity = self.shell.animation_profile_activity();
        activity.members.extend(
            self.layers
                .open_animation_members()
                .into_iter()
                .chain(self.layers.close_animation_members())
                .map(
                    |(layer, generation, output)| crate::animation::AnimationMember {
                        family: crate::animation::AnimationFamily::Layer,
                        owner: crate::animation::AnimationOwner::Layer(layer),
                        generation,
                        output,
                    },
                ),
        );
        self.animation_profiler.record_frame(
            output_name,
            submitted,
            fallbacks,
            activity,
            resources,
        );
    }

    pub(crate) fn retain_animation_profile_outputs(&mut self, outputs: &[String]) {
        self.animation_profiler.retain_outputs(outputs);
    }

    pub(crate) fn install_runtime(&mut self, runtime: crate::compositor::RuntimeData) {
        assert!(
            self.runtime.is_none(),
            "runtime data installed more than once"
        );
        self.runtime = Some(Box::new(runtime));
    }

    pub(crate) fn seat(&self) -> &smithay::input::Seat<Self> {
        &self.seat
    }

    pub(crate) fn ipc_workspace_snapshots(&self) -> Vec<crate::desktop::WorkspaceSnapshot> {
        self.shell.workspace_snapshots()
    }

    pub(crate) fn ipc_workspace_snapshot(
        &self,
        number: u8,
        output_name: Option<&str>,
    ) -> Result<Option<crate::desktop::WorkspaceSnapshot>, crate::desktop::WorkspaceSnapshotError>
    {
        self.shell.workspace_snapshot(number, output_name)
    }

    pub(crate) fn ipc_desktop_revision(&self) -> u64 {
        self.shell.desktop_revision()
    }

    pub(crate) fn ipc_view_details(&self) -> impl Iterator<Item = crate::shell::ViewDetails> {
        self.shell.view_details()
    }

    pub(crate) fn ipc_view_snapshots(&self) -> Vec<crate::shell::ToplevelSnapshot> {
        self.shell.toplevel_snapshots()
    }

    pub(crate) fn ipc_group_membership(
        &self,
        id: crate::desktop::ViewId,
    ) -> Option<crate::desktop::GroupMembership> {
        self.shell.group_membership(id)
    }

    pub(crate) fn ipc_group_memberships(
        &self,
    ) -> std::collections::HashMap<crate::desktop::ViewId, crate::desktop::GroupMembership> {
        self.shell.group_memberships()
    }

    pub(crate) fn ipc_scrolling_position(
        &self,
        id: crate::desktop::ViewId,
    ) -> Option<crate::desktop::ScrollingPosition> {
        self.shell.scrolling_position(id)
    }

    pub(crate) fn ipc_scrolling_positions(
        &self,
    ) -> std::collections::HashMap<crate::desktop::ViewId, crate::desktop::ScrollingPosition> {
        self.shell.scrolling_positions()
    }

    pub(crate) fn ipc_layer_snapshots(&self) -> Vec<crate::shell::LayerShellSnapshot> {
        self.layers.snapshots()
    }

    pub(crate) fn ipc_view_snapshot(&self, number: u64) -> Option<crate::shell::ToplevelSnapshot> {
        self.shell.toplevel_snapshot(number)
    }

    pub(crate) fn ipc_appearance_snapshot(
        &self,
        number: u64,
    ) -> Option<crate::shell::appearance::ViewAppearanceSnapshot<'_>> {
        self.shell.view_appearance_snapshot(number)
    }

    pub(crate) fn ipc_mapped_view_id(&self, number: u64) -> Option<crate::desktop::ViewId> {
        self.shell.mapped_view_id(number)
    }

    pub(crate) fn ipc_rule_snapshot(
        &self,
        view: u64,
        current_rules: &[sweets_config::WindowRule],
    ) -> Option<crate::shell::OpeningRuleSnapshot> {
        self.shell.opening_rule_snapshot(view, current_rules)
    }

    pub(crate) fn new(
        display: &DisplayHandle,
        config: &sweets_config::Config,
        cursor_theme: CursorThemeState,
        xwayland_client: Option<smithay::reexports::wayland_server::Client>,
        using_error_defaults: bool,
    ) -> Result<Self, KeyboardError> {
        super::tearing::register(display);
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(display, "sweets");
        let configured_keyboard = config.keyboard();
        let keyboard = match seat.add_keyboard(
            crate::config::keymap::names(configured_keyboard),
            configured_keyboard.repeat_delay(),
            configured_keyboard.repeat_rate(),
        ) {
            Err(KeyboardError::BadKeymap) if using_error_defaults => {
                tracing::debug!(
                    "default keyboard keymap failed; retrying without XKB environment names"
                );
                seat.add_keyboard_with_context_flags(
                    XkbConfig::default(),
                    configured_keyboard.repeat_delay(),
                    configured_keyboard.repeat_rate(),
                    xkbcommon::xkb::CONTEXT_NO_ENVIRONMENT_NAMES,
                )?
            }
            result => result?,
        };
        let mut modifiers = keyboard.modifier_state();
        modifiers.num_lock = configured_keyboard.numlock();
        keyboard.set_modifier_state(modifiers);
        let pointer = seat.add_pointer();
        let virtual_keyboard =
            virtual_keyboard::VirtualKeyboardState::new(display, keyboard.keymap_file());

        let primary_selection = PrimarySelectionState::new_with_filter::<Self, _>(
            display,
            super::client::client_may_use_primary_selection,
        );
        // pinned Smithay copies this state's filter into wlr-data-control
        let data_control_primary = PrimarySelectionState::new::<Self>(display);
        let wlr_data_control = WlrDataControlState::new::<Self, _>(
            display,
            Some(&data_control_primary),
            |client: &smithay::reexports::wayland_server::Client| {
                security::client_may_use(client, sweets_config::PermissionProtocol::DataControl)
            },
        );
        display.remove_global::<Self>(data_control_primary.global());
        let ext_data_control = ExtDataControlState::new::<Self, _>(
            display,
            Some(&primary_selection),
            |client: &smithay::reexports::wayland_server::Client| {
                security::client_may_use(client, sweets_config::PermissionProtocol::DataControl)
            },
        );
        let workspace_manager = workspace::WorkspaceManagerState::new(display);
        let foreign_toplevel = foreign_toplevel::ForeignToplevelManagerState::new(display);
        security::log_startup_policy(config.permissions());
        super::clipboard_file::guard(display);

        Ok(Self {
            runtime: None,
            compositor: SmithayCompositorState::new::<Self>(display),
            shm: super::surface::shm::create_global(display),
            shm_formats: Vec::new(),
            xdg_shell: XdgShellState::new_with_capabilities::<Self>(
                display,
                [
                    WmCapabilities::Fullscreen,
                    WmCapabilities::Maximize,
                    WmCapabilities::Minimize,
                ],
            ),
            xdg_foreign: XdgForeignState::new(display),
            layer_shell: WlrLayerShellState::new_with_filter::<Self, _>(
                display,
                security::client_is_unrestricted,
            ),
            _xdg_dialog: XdgDialogState::new::<Self>(display),
            _xdg_decoration: XdgDecorationState::new::<Self>(display),
            _output_manager: OutputManagerState::new_with_xdg_output::<Self>(display),
            _presentation: PresentationState::new::<Self>(
                display,
                smithay::utils::Monotonic::ID as u32,
            ),
            _fifo: FifoManagerState::new::<Self>(display),
            _fixes: FixesState::new::<Self>(display),
            _commit_timing: CommitTimingManagerState::new::<Self>(display),
            _security_context: SecurityContextState::new::<Self, _>(
                display,
                security::client_is_unrestricted,
            ),
            _viewporter: ViewporterState::new::<Self>(display),
            _fractional_scale: FractionalScaleManagerState::new::<Self>(display),
            _single_pixel_buffer: SinglePixelBufferState::new::<Self>(display),
            _alpha_modifier: AlphaModifierState::new::<Self>(display),
            _background_effect: super::surface::background_effect::BackgroundEffectState::new(
                display,
            ),
            _system_bell: XdgSystemBellState::new::<Self>(display),
            _toplevel_icon: super::desktop::icon::ToplevelIconState::new(display),
            _pointer_constraints: PointerConstraintsState::new::<Self>(display),
            _pointer_warp: PointerWarpManager::new::<Self>(display),
            _pointer_gestures: PointerGesturesState::new::<Self>(display),
            _relative_pointer: RelativePointerManagerState::new::<Self>(display),
            _cursor_shape: CursorShapeManagerState::new::<Self>(display),
            keyboard_shortcuts_inhibit: KeyboardShortcutsInhibitState::new::<Self>(display),
            capture: capture::CaptureProtocolState::new(display),
            activation: XdgActivationState::new::<Self>(display),
            spawn_origin: config.general().spawn_origin(),
            dmabuf: DmabufState::new(),
            dmabuf_global: None,
            explicit_sync: super::surface::explicit_sync::ExplicitSyncState::new(),
            primary_selection,
            primary_selection_enabled: config.general().primary_selection(),
            wlr_data_control,
            ext_data_control,
            workspace_manager,
            foreign_toplevel,
            gamma_control: gamma_control::GammaControlState::new(display),
            color_management: super::color_management::ColorManagementState::new(display),
            session_lock: session_lock::SessionLock::new(display),
            idle: idle::IdleState::new(display),
            output_management: output_management::OutputManagementState::new(display),
            output_power: output_power::OutputPowerState::new(display),
            pending_dmabuf_imports: Vec::new(),
            pending_security_contexts: Vec::new(),
            security_context_slots: std::rc::Rc::new(()),
            enforced_permissions: config.permissions().clone(),
            shell: ShellState::new(config),
            layers: LayerScene::with_close_animation(
                config.layer_rules(),
                layer_close_animation(config.animations()),
            ),
            disconnect_pending: Arc::new(AtomicBool::new(false)),
            responsiveness: super::responsiveness::Responsiveness::default(),
            display_handle: display.clone(),
            data_device: DataDeviceState::new::<Self>(display),
            seat_state,
            seat,
            keyboard,
            keyboard_track_layout: configured_keyboard.track_layout(),
            pending_keyboard_leds: None,
            pointer,
            popup_manager: PopupManager::default(),
            popup_grab: None,
            active_x11_keyboard_grab: None,
            dnd: dnd::DndState::default(),
            drag_scroll: Default::default(),
            selection_bridge: super::input::selection::SelectionBridgeState::default(),
            input_method: input_method::InputMethodState::new(display),
            virtual_keyboard,
            virtual_pointer: virtual_pointer::VirtualPointerState::new(display),
            pointer_extensions: pointer_extensions::PointerExtensionState::default(),
            window_grab_ended: false,
            window_grab_cancelled: false,
            pending_new_window_follow: None,
            overview_press: None,
            input: InputState::new(config),
            hot_corners: super::input::hot_corner::HotCornerState::new(
                config.hot_corners().clone(),
            ),
            cursor_theme,
            outputs: Vec::new(),
            monitor_identities: Vec::new(),
            retired_output_globals: Vec::new(),
            bound_outputs: Vec::new(),
            surfaces: Vec::new(),
            applied_commits: 0,
            timing_surfaces: Vec::new(),
            timing_recheck: false,
            frame_diagnostics: crate::frame::FrameDiagnostics::new(),
            render_unfocused: output_frame::RenderUnfocusedPacing::new(
                config.general().render_unfocused_fps(),
            ),
            deferred_commits: None,
            test_lid: None,
            animation_profiler: crate::animation::AnimationProfiler::new(),
            config_error_bars: crate::notify::ConfigErrorBars::new(config.notify().clone()),
            overlay_fades: super::overlay_fades::OverlayFades::default(),
            mode_indicator: crate::notify::ModeIndicator::new(config.mode_indicator().clone()),
            quit: super::quit::QuitState::new(config.mode_indicator().clone()),
            bindings_overlay: crate::notify::BindingsOverlay::new(
                config.bindings_overlay().clone(),
            ),
            switcher: crate::switcher::RecentSwitcher::new(config.recent_windows().clone()),
            window_cycle: None,
            switcher_overlay: crate::notify::SwitcherOverlay::new(config.recent_windows().clone()),
            switcher_generation: 0,
            switcher_reveal_pending: false,
            redraw_requested: false,
            xwayland_shell: config.xwayland().enabled().then(|| {
                smithay::wayland::xwayland_shell::XWaylandShellState::new::<Self>(display)
            }),
            _xwayland_keyboard_grab: config.xwayland().enabled().then(|| {
                smithay::wayland::xwayland_keyboard_grab::XWaylandKeyboardGrabState::new::<Self>(
                    display,
                )
            }),
            xwayland_client,
            x11_client_scale: 1.0,
            x11_primary_output: config.xwayland().primary_output().cloned(),
            xwm: None,
        })
    }

    pub(crate) fn take_pending_security_contexts(
        &mut self,
    ) -> Vec<super::session::security::PendingSecurityContext> {
        std::mem::take(&mut self.pending_security_contexts)
    }

    pub(crate) fn prune_disconnected_surfaces(&mut self) {
        self.prune_session_lock();
        self.prune_input_method_popup();
        self.finish_dnd_pointer_repair(self.input.pointer_time());
        if self.disconnect_pending.swap(false, Ordering::AcqRel) {
            let closing = self
                .shell
                .keyboard_focus_surface()
                .filter(|surface| !surface.alive());
            let close_pointer = closing
                .as_ref()
                .and_then(|surface| self.close_focus_pointer(surface));
            self.cancel_window_grab_for_dead_surface();
            self.cancel_dnd_grab_for_dead_owner();
            self.prune_responsiveness();
            let shell_removed = self.shell.prune_dead(closing.as_ref().zip(close_pointer));
            let layer_removed = self.layers.prune_dead();
            if layer_removed {
                let work_area_changed = self.sync_layer_work_areas();
                self.arm_layer_close_animations(work_area_changed);
                self.reconfigure_layer_popups();
            }
            if shell_removed || layer_removed {
                self.redraw_requested = true;
                self.repair_keyboard_focus();
                self.sync_workspace_protocol();
            }
            self.repair_pointer();
            // dead surfaces cannot leave their outputs, so drop them from the lists here
            for output in &self.outputs {
                output.output.cleanup();
            }
        }
        self.finish_virtual_pointer_retirements();
    }

    pub(crate) fn cleanup_popups(&mut self) {
        self.popup_manager.cleanup();
        let ended = self
            .popup_grab
            .as_ref()
            .is_some_and(|active| active.grab.has_ended());
        if !ended {
            return;
        }

        let grab = self.popup_grab.take();
        let resume_pointer_interactions = grab.is_some();
        let time = InputTime::now();
        if let Some(active) = grab {
            let serial = active.grab.serial();
            let pointer = self.pointer.clone();
            if pointer.has_grab(serial) {
                pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), time);
            }
            let keyboard = self.keyboard.clone();
            if keyboard.has_grab(serial) {
                keyboard.unset_grab(self);
            }
            self.resume_input_method_after_popup_grab();
        }
        self.repair_keyboard_focus();
        self.repair_pointer();
        if resume_pointer_interactions {
            self.resume_pointer_interactions(pointer_extensions::PointerSuspension::Grab, time);
        }
        self.redraw_requested = true;
    }

    pub(crate) fn cancel_active_grabs(&mut self) {
        self.cancel_ipc_pick_grab();
        self.cancel_x11_keyboard_grab();
        self.cancel_window_grab();
        self.cancel_dnd_grab();
        if let Some(active) = self.popup_grab.as_mut() {
            active.grab.ungrab(PopupUngrabStrategy::All);
        }
        self.cleanup_popups();
    }

    pub(crate) fn repair_popup_grab(&mut self) {
        let valid = self
            .popup_grab
            .as_ref()
            .is_none_or(|active| self.surface_is_visible(&active.root));
        if valid {
            return;
        }
        if let Some(active) = self.popup_grab.as_mut() {
            active.grab.ungrab(PopupUngrabStrategy::All);
        }
        self.cleanup_popups();
    }

    /// true while a staged presentation round is mid-swap. See
    /// `ShellState::presentation_swap_is_incomplete`.
    pub(crate) fn presentation_swap_is_incomplete(&self) -> bool {
        self.shell.presentation_swap_is_incomplete()
    }

    pub(crate) fn take_redraw_requested(&mut self) -> bool {
        // the shell can change presented state from a path that reports no
        // change to its caller - resuming a motion an action's capture froze
        // and did not use - so it is asked here rather than at every action.
        let shell = self.shell.take_presentation_redraw();
        // one round for every output builds the scene once
        let marked = !self.outputs.is_empty() && self.outputs.iter().all(|o| o.needs_redraw);
        let requested = std::mem::take(&mut self.redraw_requested) || shell || marked;
        if requested {
            for output in &mut self.outputs {
                output.needs_redraw = false;
            }
        }
        requested
    }

    /// takes one output that has to be drawn again without the others
    pub(crate) fn take_output_redraw(&mut self) -> Option<smithay::output::Output> {
        let output = self.outputs.iter_mut().find(|output| output.needs_redraw)?;
        output.needs_redraw = false;
        Some(output.output.clone())
    }

    pub(crate) fn take_resize_transaction_timer_update(
        &mut self,
    ) -> crate::shell::ResizeTransactionTimerUpdate {
        self.shell.take_resize_transaction_timer_update()
    }

    pub(crate) fn handle_resize_transaction_timeout(&mut self, generation: u64) {
        let owned = self.overview_owns_input();
        let pointer = self.input.pointer_location;
        let fullscreen_under_pointer = self.shell.presented_fullscreen_at(pointer);
        self.shell.handle_resize_transaction_timeout(generation);
        if owned && !self.overview_owns_input() {
            self.finish_overview_change();
        }
        self.release_resize_transaction_blockers();
        if fullscreen_under_pointer != self.shell.presented_fullscreen_at(pointer) {
            self.repair_pointer();
        }
        self.redraw_requested = true;
    }

    pub(crate) fn replace_animations_config(
        &mut self,
        animations: sweets_config::AnimationsConfig,
    ) -> bool {
        let previous_overlay_animation = self.overlay_animation();
        let owned = self.overview_owns_input();
        let shell = self.shell.replace_animations_config(animations);
        let overlays = self.replace_overlay_animation(previous_overlay_animation);
        if owned && !self.overview_owns_input() {
            self.finish_overview_change();
        } else if shell {
            self.sync_surface_output_membership();
        }
        // the layer scene keeps its own copy because it gates more than
        // admission: an ineligible session must not cache a renderer image for
        // every layer root either.
        let layer_close_changed = self
            .layers
            .replace_close_animation(layer_close_animation(animations));
        let layer_open = animations.layer_open();
        let layer_open_changed =
            (!animations.enabled() || !layer_open.enabled() || layer_open.duration().is_zero())
                && self.layers.settle_open_transitions();
        if layer_open_changed {
            tracing::debug!("settled disabled layer opening animations");
        }
        shell || layer_open_changed || layer_close_changed || overlays
    }

    pub(crate) fn prepare_window_move_frame(
        &mut self,
        output_name: &str,
        sampled_at: std::time::Duration,
    ) -> bool {
        self.shell
            .prepare_window_move_frame(output_name, sampled_at)
    }

    pub(crate) fn prepare_window_relayout_frame(
        &mut self,
        sampled_at: std::time::Duration,
        ready_outputs: &[String],
    ) -> bool {
        self.shell
            .prepare_window_relayout_frame(sampled_at, ready_outputs)
    }

    pub(crate) fn replace_tabs_paints(
        &mut self,
        tabs: sweets_config::TabsConfig,
        icon_theme_changed: bool,
    ) {
        self.redraw_requested |= self.shell.replace_tabs_paints(tabs, icon_theme_changed);
    }

    /// advances border crossfades once per turn across all outputs
    pub(crate) fn prepare_border_frame(&mut self, sampled_at: std::time::Duration) -> bool {
        let captured = self.captured_view_ids();
        self.shell.prepare_border_frame(sampled_at, &captured)
    }

    pub(crate) fn accept_border_frame(&self) -> bool {
        self.shell.accept_border_frame()
    }

    /// advances every live window-opacity crossfade, once per compositor turn
    pub(crate) fn prepare_opacity_frame(&mut self, sampled_at: std::time::Duration) -> bool {
        self.shell.prepare_opacity_frame(sampled_at)
    }

    pub(crate) fn accept_opacity_frame(&self) -> bool {
        self.shell.accept_opacity_frame()
    }

    pub(crate) fn refresh_geometry_motion_pacing(&mut self) {
        self.shell.refresh_geometry_motion_pacing();
    }

    pub(crate) fn prepare_window_open_frame(
        &mut self,
        output_name: &str,
        sampled_at: std::time::Duration,
    ) -> bool {
        self.shell
            .prepare_window_open_frame(output_name, sampled_at)
    }

    pub(crate) fn prepare_window_close_frame(
        &mut self,
        output_name: &str,
        sampled_at: std::time::Duration,
    ) -> bool {
        self.shell
            .prepare_window_close_frame(output_name, sampled_at)
    }

    pub(crate) fn prepare_workspace_transition_frame(
        &mut self,
        output_name: &str,
        sampled_at: std::time::Duration,
    ) -> bool {
        self.shell
            .prepare_workspace_transition_frame(output_name, sampled_at)
    }

    pub(crate) fn accept_window_move_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.shell.accept_window_move_frame(output_name);
        if accepted {
            self.sync_surface_output_membership();
        }
        accepted
    }

    pub(crate) fn accept_window_relayout_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.shell.accept_window_relayout_frame(output_name);
        if accepted {
            self.sync_surface_output_membership();
        }
        accepted
    }

    /// advances every live layer transition on one output, both halves.
    pub(crate) fn prepare_layer_frame(
        &mut self,
        output_name: &str,
        sampled_at: std::time::Duration,
    ) -> bool {
        let open = self.layers.prepare_open_frame(output_name, sampled_at);
        let close = self.layers.prepare_close_frame(output_name, sampled_at);
        open || close
    }

    pub(crate) fn accept_layer_frame(&mut self, output_name: &str) -> bool {
        let open = self.layers.accept_open_frame(output_name);
        let close = self.layers.accept_close_frame(output_name);
        open || close
    }

    pub(crate) fn accept_window_open_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.shell.accept_window_open_frame(output_name);
        if accepted {
            self.sync_surface_output_membership();
        }
        accepted
    }

    pub(crate) fn accept_window_close_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.shell.accept_window_close_frame(output_name);
        if accepted {
            self.sync_surface_output_membership();
        }
        accepted
    }

    pub(crate) fn accept_workspace_transition_frame(&mut self, output_name: &str) -> bool {
        let before = self.overview_owns_input();
        let accepted = self.shell.accept_workspace_transition_frame(output_name);
        if before && !self.overview_owns_input() {
            self.finish_overview_change();
        } else if accepted {
            self.refresh_overview_grab_target();
            self.sync_surface_output_membership();
        }
        if self.shell.workspace_transition_paces_output(output_name) {
            self.request_redraw();
        }
        accepted
    }

    pub(crate) fn materialize_window_resize_frame(&mut self, output_name: &str) -> bool {
        self.shell.materialize_window_resize_frame(output_name)
    }

    pub(crate) fn resume_queued_resize_transaction(&mut self) -> bool {
        self.shell.resume_queued_resize_transaction()
    }

    /// settles every cosmetic transition on the desktop, layer surfaces included.
    pub(crate) fn settle_visual_presentation(&mut self) -> bool {
        let owned = self.overview_owns_input();
        let shell = self.shell.settle_visual_presentation();
        let open = self.layers.settle_open_transitions();
        let close = self.layers.settle_close_transitions();
        let overlays = self.settle_overlay_fades();
        if owned && !self.overview_owns_input() {
            self.finish_overview_change();
        } else if shell {
            self.sync_surface_output_membership();
        }
        shell || open || close || overlays
    }

    pub(crate) fn settle_window_open_fades(&mut self) -> bool {
        let changed = self.shell.settle_window_open_fades();
        if changed {
            self.sync_surface_output_membership();
        }
        changed
    }

    pub(crate) fn settle_window_close_fades(&mut self) -> bool {
        let changed = self.shell.settle_window_close_fades();
        if changed {
            self.sync_surface_output_membership();
        }
        changed
    }

    /// retires every layer close, for the same degraded recovery a window
    /// close takes: the renderer could not produce a closing image, so the
    /// transition has nothing left to draw.
    pub(crate) fn settle_layer_close_transitions(&mut self) -> bool {
        self.layers.settle_close_transitions()
    }

    pub(crate) fn settle_special_workspace_transition(&mut self) -> bool {
        let changed = self.shell.settle_special_workspace_transition();
        if changed {
            self.sync_surface_output_membership();
        }
        changed
    }

    pub(crate) fn settle_window_relayout(&mut self) -> bool {
        let changed = self.shell.settle_window_relayout();
        if changed {
            self.sync_surface_output_membership();
        }
        changed
    }

    /// applies commits held back by the explicit-sync emulation.
    ///
    /// runs once per turn before dispatching clients, so a buffered commit
    /// lands one full render after it arrived, exactly as an acquire fence
    /// would delay it.
    pub(crate) fn release_deferred_commits(&mut self) {
        let Some(deferred) = self.deferred_commits.as_mut() else {
            return;
        };
        let clients = deferred.release();
        if clients.is_empty() {
            return;
        }
        let display = self.display_handle.clone();
        for client in clients {
            super::client::compositor_state_for_client(&client).blocker_cleared(self, &display);
        }
        self.request_timing_recheck();
    }

    pub(crate) fn release_resize_transaction_blockers(&mut self) {
        let pointer = self.input.pointer_location;
        let fullscreen_under_pointer = self.shell.presented_fullscreen_at(pointer);
        let display = self.display_handle.clone();
        loop {
            self.shell.finish_ready_resize_transaction();
            let clients = self.shell.take_released_resize_clients();
            if clients.is_empty() {
                break;
            }
            for client in clients {
                super::client::compositor_state_for_client(&client).blocker_cleared(self, &display);
            }
        }
        if fullscreen_under_pointer != self.shell.presented_fullscreen_at(pointer) {
            self.repair_pointer();
        }
        self.finish_pending_new_window_follow();
    }

    pub(crate) fn keyboard(&self) -> KeyboardHandle<Self> {
        self.keyboard.clone()
    }

    pub(crate) fn input_state(&mut self) -> &mut InputState {
        &mut self.input
    }

    pub(in crate::protocol) fn end_popup_grab_for_root(&mut self, root: &WlSurface) {
        if let Some(active) = self
            .popup_grab
            .as_mut()
            .filter(|active| active.root == *root)
        {
            active.grab.ungrab(PopupUngrabStrategy::All);
        }
    }
}

impl super::State {
    pub(crate) fn take_tab_text_request(&mut self) -> Option<crate::notify::tabs::TabsRequest> {
        let outputs = self
            .outputs
            .iter()
            .map(|output| {
                crate::notify::output_spec(
                    output.output.name(),
                    output.output.current_location(),
                    output.size,
                    output.output.current_scale().fractional_scale(),
                )
            })
            .collect::<Vec<_>>();
        self.shell.take_tab_text_request(&outputs)
    }
    pub(crate) fn retry_tab_text_render(&mut self) {
        self.shell.retry_tab_text_render();
    }
    pub(crate) fn apply_tab_text_result(&mut self, result: crate::notify::tabs::TabsResult) {
        self.redraw_requested |= self.shell.apply_tab_text_result(result);
    }
}
