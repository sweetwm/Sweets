use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use smithay::{
    backend::renderer::utils::on_commit_buffer_handler,
    delegate_compositor, delegate_cursor_shape, delegate_output, delegate_pointer_constraints,
    delegate_pointer_gestures, delegate_relative_pointer, delegate_shm,
    delegate_single_pixel_buffer, delegate_xdg_dialog,
    desktop::{PopupGrab, PopupManager, PopupUngrabStrategy},
    input::{
        Seat, SeatState,
        keyboard::{Error as KeyboardError, KeyboardHandle, LedState, XkbConfig},
        pointer::PointerHandle,
    },
    output::Output,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::WmCapabilities,
        wayland_server::{
            Client, DisplayHandle,
            backend::{ClientData, ClientId, DisconnectReason, GlobalId},
            protocol::{wl_buffer, wl_output::WlOutput, wl_surface::WlSurface},
        },
    },
    utils::{ClockSource, SERIAL_COUNTER},
    wayland::{
        buffer::BufferHandler,
        compositor::{
            CompositorClientState, CompositorHandler, CompositorState as SmithayCompositorState,
        },
        cursor_shape::CursorShapeManagerState,
        dmabuf::{DmabufGlobal, DmabufState},
        fractional_scale::FractionalScaleManagerState,
        keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitState,
        output::{OutputHandler, OutputManagerState},
        pointer_constraints::PointerConstraintsState,
        pointer_gestures::PointerGesturesState,
        presentation::PresentationState,
        relative_pointer::RelativePointerManagerState,
        security_context::{SecurityContext, SecurityContextListenerSource, SecurityContextState},
        selection::{
            data_device::DataDeviceState,
            ext_data_control::DataControlState as ExtDataControlState,
            primary_selection::PrimarySelectionState,
            wlr_data_control::DataControlState as WlrDataControlState,
        },
        shell::wlr_layer::WlrLayerShellState,
        shell::xdg::{XdgShellState, decoration::XdgDecorationState, dialog::XdgDialogState},
        shm::{ShmHandler, ShmState},
        single_pixel_buffer::SinglePixelBufferState,
        viewporter::ViewporterState,
        xdg_activation::XdgActivationState,
        xdg_system_bell::XdgSystemBellState,
    },
};
use tracing::{debug, trace};

use crate::{
    cursor::CursorThemeState,
    input::InputState,
    shell::{LayerScene, ShellState, SurfaceTransition},
};

mod actions;
mod activation;
mod capture;
pub(crate) use capture::CaptureRequest;
mod compatibility;
mod config;
mod decoration;
mod dmabuf;
mod dnd;
mod foreign_toplevel;
mod gamma_control;
mod idle;
pub(crate) use idle::IdleTimerUpdate;
mod input_method;
mod keyboard_shortcuts;
mod layer;
mod output;
mod output_management;
mod output_power;
mod pointer;
mod pointer_extensions;
mod scene;
mod seat;
mod security;
mod selection;
mod session_lock;
mod surface_state;
mod system_bell;
mod virtual_input;
mod virtual_keyboard;
mod virtual_pointer;
mod window_grab;
mod workspace;
mod xdg;
mod xdg_foreign;

use self::xdg_foreign::XdgForeignState;

pub(crate) struct State {
    compositor: SmithayCompositorState,
    shm: ShmState,
    xdg_shell: XdgShellState,
    xdg_foreign: XdgForeignState,
    layer_shell: WlrLayerShellState,
    _xdg_dialog: XdgDialogState,
    _xdg_decoration: XdgDecorationState,
    _output_manager: OutputManagerState,
    _presentation: PresentationState,
    _security_context: SecurityContextState,
    _viewporter: ViewporterState,
    _fractional_scale: FractionalScaleManagerState,
    _single_pixel_buffer: SinglePixelBufferState,
    _system_bell: XdgSystemBellState,
    _pointer_constraints: PointerConstraintsState,
    _pointer_gestures: PointerGesturesState,
    _relative_pointer: RelativePointerManagerState,
    _cursor_shape: CursorShapeManagerState,
    keyboard_shortcuts_inhibit: KeyboardShortcutsInhibitState,
    capture: capture::CaptureProtocolState,
    activation: XdgActivationState,
    dmabuf: DmabufState,
    dmabuf_global: Option<DmabufGlobal>,
    primary_selection: PrimarySelectionState,
    wlr_data_control: WlrDataControlState,
    ext_data_control: ExtDataControlState,
    workspace_manager: workspace::WorkspaceManagerState,
    foreign_toplevel: foreign_toplevel::ForeignToplevelManagerState,
    gamma_control: gamma_control::GammaControlState,
    session_lock: session_lock::SessionLock,
    idle: idle::IdleState,
    output_management: output_management::OutputManagementState,
    output_power: output_power::OutputPowerState,
    pending_dmabuf_imports: Vec<dmabuf::PendingDmabufImport>,
    pending_security_contexts: Vec<(SecurityContextListenerSource, SecurityContext)>,
    security_context_count: usize,
    shell: ShellState,
    layers: LayerScene,
    disconnect_pending: Arc<AtomicBool>,
    display_handle: DisplayHandle,
    data_device: DataDeviceState,
    seat_state: SeatState<Self>,
    seat: Seat<Self>,
    keyboard: KeyboardHandle<Self>,
    pending_keyboard_leds: Option<LedState>,
    pointer: PointerHandle<Self>,
    popup_manager: PopupManager,
    popup_grab: Option<ActivePopupGrab>,
    dnd: dnd::DndState,
    input_method: input_method::InputMethodState,
    virtual_keyboard: virtual_keyboard::VirtualKeyboardState,
    virtual_pointer: virtual_pointer::VirtualPointerState,
    pointer_extensions: pointer_extensions::PointerExtensionState,
    window_grab_ended: bool,
    window_grab_cancelled: bool,
    input: InputState,
    cursor_theme: CursorThemeState,
    outputs: Vec<output::RegisteredOutput>,
    retired_output_globals: Vec<GlobalId>,
    redraw_requested: bool,
}

impl State {
    pub(crate) fn ipc_workspace_snapshots(&self) -> Vec<crate::desktop::WorkspaceSnapshot> {
        self.shell.workspace_snapshots()
    }

    pub(crate) fn ipc_view_snapshots(&self) -> Vec<crate::shell::ToplevelSnapshot> {
        self.shell.toplevel_snapshots()
    }

    pub(crate) fn new(
        display: &DisplayHandle,
        config: &sweets_config::Config,
        cursor_theme: CursorThemeState,
    ) -> Result<Self, KeyboardError> {
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(display, "sweets");
        let configured_keyboard = config.keyboard();
        let xkb_config = XkbConfig {
            rules: configured_keyboard.rules(),
            model: configured_keyboard.model(),
            layout: configured_keyboard.layout(),
            variant: configured_keyboard.variant(),
            options: (!configured_keyboard.options().is_empty())
                .then(|| configured_keyboard.options().to_owned()),
        };
        let keyboard = seat.add_keyboard(
            xkb_config,
            configured_keyboard.repeat_delay(),
            configured_keyboard.repeat_rate(),
        )?;
        let mut modifiers = keyboard.modifier_state();
        modifiers.num_lock = configured_keyboard.numlock();
        keyboard.set_modifier_state(modifiers);
        let pointer = seat.add_pointer();

        let primary_selection = PrimarySelectionState::new::<Self>(display);
        let wlr_data_control = WlrDataControlState::new::<Self, _>(
            display,
            Some(&primary_selection),
            security::client_is_unrestricted,
        );
        let ext_data_control = ExtDataControlState::new::<Self, _>(
            display,
            Some(&primary_selection),
            security::client_is_unrestricted,
        );
        let workspace_manager = workspace::WorkspaceManagerState::new(display);
        let foreign_toplevel = foreign_toplevel::ForeignToplevelManagerState::new(display);

        Ok(Self {
            compositor: SmithayCompositorState::new::<Self>(display),
            shm: ShmState::new::<Self>(display, []),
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
            _security_context: SecurityContextState::new::<Self, _>(
                display,
                security::client_is_unrestricted,
            ),
            _viewporter: ViewporterState::new::<Self>(display),
            _fractional_scale: FractionalScaleManagerState::new::<Self>(display),
            _single_pixel_buffer: SinglePixelBufferState::new::<Self>(display),
            _system_bell: XdgSystemBellState::new::<Self>(display),
            _pointer_constraints: PointerConstraintsState::new::<Self>(display),
            _pointer_gestures: PointerGesturesState::new::<Self>(display),
            _relative_pointer: RelativePointerManagerState::new::<Self>(display),
            _cursor_shape: CursorShapeManagerState::new::<Self>(display),
            keyboard_shortcuts_inhibit: KeyboardShortcutsInhibitState::new::<Self>(display),
            capture: capture::CaptureProtocolState::new(display),
            activation: XdgActivationState::new::<Self>(display),
            dmabuf: DmabufState::new(),
            dmabuf_global: None,
            primary_selection,
            wlr_data_control,
            ext_data_control,
            workspace_manager,
            foreign_toplevel,
            gamma_control: gamma_control::GammaControlState::new(display),
            session_lock: session_lock::SessionLock::new(display),
            idle: idle::IdleState::new(display),
            output_management: output_management::OutputManagementState::new(display),
            output_power: output_power::OutputPowerState::new(display),
            pending_dmabuf_imports: Vec::new(),
            pending_security_contexts: Vec::new(),
            security_context_count: 0,
            shell: ShellState::new(
                crate::layout::MasterRatio::new(config.layout().master_percent()),
                crate::layout::LayoutGaps::from_config(config.gaps()),
                *config.border(),
                config.workspace_rules(),
            ),
            layers: LayerScene::default(),
            disconnect_pending: Arc::new(AtomicBool::new(false)),
            display_handle: display.clone(),
            data_device: DataDeviceState::new::<Self>(display),
            seat_state,
            seat,
            keyboard,
            pending_keyboard_leds: None,
            pointer,
            popup_manager: PopupManager::default(),
            popup_grab: None,
            dnd: dnd::DndState::default(),
            input_method: input_method::InputMethodState::new(display),
            virtual_keyboard: virtual_keyboard::VirtualKeyboardState::new(display),
            virtual_pointer: virtual_pointer::VirtualPointerState::new(display),
            pointer_extensions: pointer_extensions::PointerExtensionState::default(),
            window_grab_ended: false,
            window_grab_cancelled: false,
            input: InputState::new(config),
            cursor_theme,
            outputs: Vec::new(),
            retired_output_globals: Vec::new(),
            redraw_requested: false,
        })
    }

    pub(crate) fn new_connection_data(&self) -> ConnectionData {
        self.connection_data(false)
    }

    pub(crate) fn new_restricted_connection_data(&self) -> ConnectionData {
        self.connection_data(true)
    }

    pub(crate) fn take_pending_security_contexts(
        &mut self,
    ) -> Vec<(SecurityContextListenerSource, SecurityContext)> {
        std::mem::take(&mut self.pending_security_contexts)
    }

    fn connection_data(&self, restricted: bool) -> ConnectionData {
        ConnectionData {
            compositor: CompositorClientState::default(),
            disconnect_pending: Arc::clone(&self.disconnect_pending),
            restricted,
        }
    }

    pub(crate) fn prune_disconnected_surfaces(&mut self) {
        self.prune_session_lock();
        self.prune_input_method_popup();
        self.finish_dnd_pointer_repair(0);
        if self.disconnect_pending.swap(false, Ordering::AcqRel) {
            self.cancel_window_grab();
            self.cancel_dnd_grab();
            let shell_removed = self.shell.prune_dead();
            let layer_removed = self.layers.prune_dead();
            if layer_removed {
                self.sync_layer_work_areas();
                self.reconfigure_layer_popups();
            }
            if shell_removed || layer_removed {
                self.redraw_requested = true;
                self.repair_keyboard_focus();
            }
            self.repair_pointer();
        }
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
        if let Some(active) = grab {
            let serial = active.grab.serial();
            let pointer = self.pointer.clone();
            if pointer.has_grab(serial) {
                pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), 0);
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
            self.resume_pointer_interactions(pointer_extensions::PointerSuspension::Grab, 0);
        }
        self.redraw_requested = true;
    }

    pub(crate) fn cancel_active_grabs(&mut self) {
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

    pub(crate) fn take_redraw_requested(&mut self) -> bool {
        std::mem::take(&mut self.redraw_requested)
    }

    pub(crate) fn keyboard(&self) -> KeyboardHandle<Self> {
        self.keyboard.clone()
    }

    pub(crate) fn input_state(&mut self) -> &mut InputState {
        &mut self.input
    }

    fn end_popup_grab_for_root(&mut self, root: &WlSurface) {
        if let Some(active) = self
            .popup_grab
            .as_mut()
            .filter(|active| active.root == *root)
        {
            active.grab.ungrab(PopupUngrabStrategy::All);
        }
    }
}

struct ActivePopupGrab {
    root: WlSurface,
    grab: PopupGrab<State>,
}

pub(crate) struct ConnectionData {
    compositor: CompositorClientState,
    disconnect_pending: Arc<AtomicBool>,
    restricted: bool,
}

impl ClientData for ConnectionData {
    fn initialized(&self, _client_id: ClientId) {
        trace!("initialized Wayland client");
    }

    fn disconnected(&self, _client_id: ClientId, reason: DisconnectReason) {
        self.disconnect_pending.store(true, Ordering::Release);
        debug!(?reason, "disconnected Wayland client");
    }
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut SmithayCompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        // The listening socket is the only client insertion path until XWayland
        // support, and it always attaches ConnectionData.
        client
            .get_data::<ConnectionData>()
            .map(|data| &data.compositor)
            .unwrap_or_else(|| unreachable!("Sweets registers every client with ConnectionData"))
    }

    fn new_subsurface(&mut self, surface: &WlSurface, parent: &WlSurface) {
        self.sync_new_subsurface_state(surface, parent);
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        let lock_commit = self.handle_session_lock_commit(surface);
        let cursor_changed = self.handle_cursor_surface_commit(surface);
        let dnd_icon_changed = self.handle_dnd_icon_commit(surface);
        let was_visible = self.surface_is_visible(surface);
        self.popup_manager.commit(surface);
        let input_method_mapping_changed = self.handle_input_method_popup_commit(surface);
        let layer_commit = self.layers.handle_commit(surface);
        if layer_commit.root_unmapped {
            self.dismiss_popups_for_root(surface);
        }
        if layer_commit.arranged {
            self.sync_layer_work_areas();
            self.reconfigure_layer_popups();
        }
        let transition = self.shell.handle_commit(surface);
        let membership_changed = input_method_mapping_changed
            || layer_commit.membership_changed
            || !matches!(transition, SurfaceTransition::None);
        let repair_pointer = match transition {
            SurfaceTransition::None => {
                layer_commit.membership_changed || input_method_mapping_changed
            }
            SurfaceTransition::Mapped(surface) => {
                if !self.is_session_locked() {
                    let change = self.shell.focus_toplevel(&surface);
                    self.apply_keyboard_focus(change);
                }
                true
            }
            SurfaceTransition::Unmapped(surface) => {
                self.cancel_window_grab_for_surface(&surface);
                self.dismiss_popups_for_root(&surface);
                true
            }
            SurfaceTransition::PopupMapped | SurfaceTransition::PopupUnmapped => true,
        };
        self.repair_keyboard_focus();
        if membership_changed {
            self.sync_surface_output_membership();
            self.sync_foreign_toplevel_protocol();
        }
        if repair_pointer {
            self.repair_pointer();
        }
        if lock_commit
            || cursor_changed
            || dnd_icon_changed
            || input_method_mapping_changed
            || layer_commit.redraw
            || was_visible
            || self.surface_is_visible(surface)
        {
            self.redraw_requested = true;
        }
    }

    fn destroyed(&mut self, surface: &WlSurface) {
        let was_visible = self.surface_is_visible(surface);
        self.xdg_foreign_surface_destroyed(surface);
        let input_method_popup_removed = self.remove_input_method_popup_surface(surface);
        self.pointer_surface_destroyed(surface);
        self.cancel_window_grab_for_surface(surface);
        self.forget_cursor_surface(surface);
        self.forget_dnd_icon_surface(surface);
        let layer_root = self.layers.is_layer_root(surface);
        if layer_root {
            self.dismiss_popups_for_root(surface);
        }
        let removed_layer = self.layers.remove_surface(surface);
        if removed_layer {
            self.sync_layer_work_areas();
            self.reconfigure_layer_popups();
        }
        if self.shell.remove_surface(surface) || removed_layer {
            for output in &self.outputs {
                output.output.leave(surface);
            }
            self.repair_keyboard_focus();
            self.sync_foreign_toplevel_protocol();
        }
        self.repair_pointer();
        self.redraw_requested |= was_visible || input_method_popup_removed;
    }
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl OutputHandler for State {
    fn output_bound(&mut self, output: Output, wl_output: WlOutput) {
        self.workspace_manager.output_bound(&output, &wl_output);
        self.foreign_toplevel.output_bound(&output, &wl_output);
    }
}

delegate_compositor!(State);
delegate_cursor_shape!(State);
delegate_output!(State);
delegate_pointer_constraints!(State);
delegate_pointer_gestures!(State);
delegate_relative_pointer!(State);
delegate_shm!(State);
delegate_single_pixel_buffer!(State);
delegate_xdg_dialog!(State);
