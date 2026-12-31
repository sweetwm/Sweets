use std::sync::{Arc, atomic::AtomicBool};

use smithay::{
    delegate_dispatch2,
    desktop::{PopupGrab, PopupManager},
    input::{
        Seat, SeatState,
        keyboard::{KeyboardHandle, LedState},
        pointer::PointerHandle,
    },
    reexports::wayland_server::{
        Client, DisplayHandle, Weak,
        backend::GlobalId,
        protocol::{wl_output::WlOutput, wl_surface::WlSurface},
    },
    wayland::{
        alpha_modifier::AlphaModifierState,
        commit_timing::CommitTimingManagerState,
        compositor::CompositorState as SmithayCompositorState,
        cursor_shape::CursorShapeManagerState,
        dmabuf::{DmabufGlobal, DmabufState},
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
        shm::ShmState,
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

mod actions;
mod capture;
mod focus_window;
mod overview;
mod scratchpad;
pub(crate) use capture::{CaptureRequest, CaptureScene};
pub(crate) use output::management::rules_from_heads;
pub(crate) use scratchpad::ScratchpadRequestError;
mod client;
mod client_file;
mod clipboard_file;
pub(crate) mod color_management;
pub(crate) use client::{surface_client_pid, surface_client_scale, surface_sandbox_identity};
pub(crate) mod binding_mode;
mod bindings_overlay;
mod config;
mod config_error;
mod desktop;
mod input;
pub(crate) use input::KeyboardFocusTarget;
mod output;
mod quit;
mod remembered_geometry;
mod responsiveness;
pub(crate) use output::{lifecycle::OUTPUT_GLOBAL_GRACE, render::FinishedScene};
pub(crate) use responsiveness::{ForceCloseOutcome, PING_TIMEOUT, TERMINATE_GRACE};
mod overlay_fades;
mod scene;
mod session;
mod shell;
mod state;
pub(crate) mod surface;
mod switcher;
pub(crate) mod tearing;
pub(crate) mod test_workspace;
mod unhandled;
mod xwayland;

pub(crate) use desktop::icon::{CommittedToplevelIcon, committed_toplevel_icon};
pub(crate) use output::frame::{FrameTimerUpdate, RenderTimerUpdate, RenderUnfocusedTimerUpdate};
pub(crate) use session::IdleTimerUpdate;
pub(crate) use surface::background_effect::{
    committed_blur_region_for_render, surface_tree_has_blur,
};

use self::{
    desktop::{toplevel as foreign_toplevel, workspace},
    input::{
        dnd, extensions as pointer_extensions, method as input_method,
        synthetic::{keyboard as virtual_keyboard, pointer as virtual_pointer},
    },
    output::{
        frame as output_frame, gamma as gamma_control, lifecycle as output_lifecycle,
        management as output_management, power as output_power,
    },
    session::{idle, lock as session_lock, security},
    shell::foreign as xdg_foreign,
    surface::{dmabuf, state as surface_state},
    xdg_foreign::XdgForeignState,
};
pub(crate) use client::ConnectionData;

pub(crate) struct State {
    runtime: Option<Box<crate::compositor::RuntimeData>>,
    compositor: SmithayCompositorState,
    shm: ShmState,
    /// what clients are told, because Smithay keeps its own list private
    shm_formats: Vec<smithay::reexports::wayland_server::protocol::wl_shm::Format>,
    xdg_shell: XdgShellState,
    xdg_foreign: XdgForeignState,
    layer_shell: WlrLayerShellState,
    _xdg_dialog: XdgDialogState,
    _xdg_decoration: XdgDecorationState,
    _output_manager: OutputManagerState,
    _presentation: PresentationState,
    _fifo: FifoManagerState,
    _fixes: FixesState,
    _commit_timing: CommitTimingManagerState,
    _security_context: SecurityContextState,
    _viewporter: ViewporterState,
    _fractional_scale: FractionalScaleManagerState,
    _single_pixel_buffer: SinglePixelBufferState,
    _alpha_modifier: AlphaModifierState,
    _background_effect: surface::background_effect::BackgroundEffectState,
    _system_bell: XdgSystemBellState,
    _toplevel_icon: desktop::icon::ToplevelIconState,
    _pointer_constraints: PointerConstraintsState,
    _pointer_warp: PointerWarpManager,
    _pointer_gestures: PointerGesturesState,
    _relative_pointer: RelativePointerManagerState,
    _cursor_shape: CursorShapeManagerState,
    keyboard_shortcuts_inhibit: KeyboardShortcutsInhibitState,
    capture: capture::CaptureProtocolState,
    activation: XdgActivationState,
    /// the policy a spawn binding mints its activation token under
    spawn_origin: sweets_config::SpawnOrigin,
    dmabuf: DmabufState,
    dmabuf_global: Option<DmabufGlobal>,
    explicit_sync: surface::explicit_sync::ExplicitSyncState,
    primary_selection: PrimarySelectionState,
    primary_selection_enabled: bool,
    wlr_data_control: WlrDataControlState,
    ext_data_control: ExtDataControlState,
    workspace_manager: workspace::WorkspaceManagerState,
    foreign_toplevel: foreign_toplevel::ForeignToplevelManagerState,
    gamma_control: gamma_control::GammaControlState,
    color_management: color_management::ColorManagementState,
    session_lock: session_lock::SessionLock,
    idle: idle::IdleState,
    output_management: output_management::OutputManagementState,
    output_power: output_power::OutputPowerState,
    pending_dmabuf_imports: Vec<dmabuf::PendingDmabufImport>,
    pending_security_contexts: Vec<session::security::PendingSecurityContext>,
    /// one more reference exists for every open security-context listener
    security_context_slots: std::rc::Rc<()>,
    /// the permission policy read at startup; a reload never replaces it
    enforced_permissions: sweets_config::PermissionPolicy,
    shell: ShellState,
    layers: LayerScene,
    disconnect_pending: Arc<AtomicBool>,
    responsiveness: responsiveness::Responsiveness,
    pub(crate) display_handle: DisplayHandle,
    data_device: DataDeviceState,
    seat_state: SeatState<Self>,
    seat: Seat<Self>,
    keyboard: KeyboardHandle<Self>,
    keyboard_track_layout: sweets_config::KeyboardTrackLayout,
    pending_keyboard_leds: Option<LedState>,
    pointer: PointerHandle<Self>,
    popup_manager: PopupManager,
    popup_grab: Option<ActivePopupGrab>,
    active_x11_keyboard_grab: Option<WlSurface>,
    dnd: dnd::DndState,
    drag_scroll: input::drag_scroll::DragScroll,
    selection_bridge: input::selection::SelectionBridgeState,
    input_method: input_method::InputMethodState,
    virtual_keyboard: virtual_keyboard::VirtualKeyboardState,
    virtual_pointer: virtual_pointer::VirtualPointerState,
    pointer_extensions: pointer_extensions::PointerExtensionState,
    window_grab_ended: bool,
    window_grab_cancelled: bool,
    pending_new_window_follow: Option<PendingNewWindowFollow>,
    overview_press: Option<overview::OverviewPress>,
    input: InputState,
    hot_corners: input::hot_corner::HotCornerState,
    cursor_theme: CursorThemeState,
    outputs: Vec<output_lifecycle::RegisteredOutput>,
    monitor_identities: Vec<crate::desktop::MonitorOutputIdentity>,
    /// globals of removed outputs whose removal is not scheduled yet
    retired_output_globals: Vec<GlobalId>,
    /// every bound `wl_output` with its output, which must outlive it: Smithay panics when a client
    /// asks for the `xdg_output` of one whose output is gone
    bound_outputs: Vec<(smithay::output::Output, Weak<WlOutput>)>,
    surfaces: Vec<Weak<WlSurface>>,
    /// counts commits, so that a kept scene can tell whether one was applied since
    applied_commits: u64,
    /// every surface with an unsignalled commit timer or a current FIFO barrier. It may also hold
    /// surfaces that stopped waiting, until the next timing cleanup drops them
    timing_surfaces: Vec<Weak<WlSurface>>,
    /// run the next turn without sleeping, so its timing cleanup sees the commits just applied
    pub(crate) timing_recheck: bool,
    frame_diagnostics: crate::frame::FrameDiagnostics,
    render_unfocused: output_frame::RenderUnfocusedPacing,
    pub(crate) deferred_commits: Option<surface::deferred_commit::DeferredCommits>,
    pub(crate) test_lid: Option<crate::backend::test_lid::TestLid>,
    animation_profiler: crate::animation::AnimationProfiler,
    config_error_bars: crate::notify::ConfigErrorBars,
    overlay_fades: overlay_fades::OverlayFades,
    mode_indicator: crate::notify::ModeIndicator,
    quit: quit::QuitState,
    bindings_overlay: crate::notify::BindingsOverlay,
    switcher: crate::switcher::RecentSwitcher,
    window_cycle: Option<focus_window::WindowCycle>,
    switcher_overlay: crate::notify::SwitcherOverlay,
    switcher_generation: u64,
    switcher_reveal_pending: bool,
    redraw_requested: bool,
    xwayland_shell: Option<smithay::wayland::xwayland_shell::XWaylandShellState>,
    _xwayland_keyboard_grab:
        Option<smithay::wayland::xwayland_keyboard_grab::XWaylandKeyboardGrabState>,
    xwayland_client: Option<Client>,
    x11_client_scale: f64,
    x11_primary_output: Option<sweets_config::MonitorSelector>,
    xwm: Option<smithay::xwayland::X11Wm>,
}

struct ActivePopupGrab {
    root: WlSurface,
    grab: PopupGrab<State>,
}

struct PendingNewWindowFollow {
    surface: WlSurface,
}

delegate_dispatch2!(State);

impl std::ops::Deref for State {
    type Target = crate::compositor::RuntimeData;

    fn deref(&self) -> &Self::Target {
        self.runtime
            .as_deref()
            .expect("runtime data is unavailable in a protocol-only test state")
    }
}

impl std::ops::DerefMut for State {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.runtime
            .as_deref_mut()
            .expect("runtime data is unavailable in a protocol-only test state")
    }
}
