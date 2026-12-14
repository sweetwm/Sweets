use serde::{Deserialize, Serialize};

use crate::{
    InputId, LayerId, LayoutKind, MasterPosition, OutputId, WindowId, WorkspaceId,
    WorkspaceLocation,
};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    pub compositor_version: String,
    pub protocol_version: u16,
    pub queries: Vec<String>,
    pub actions: Vec<String>,
    pub events: Vec<String>,
    pub streams: Vec<String>,
    pub max_request_bytes: u32,
    pub max_response_bytes: u32,
    pub max_event_bytes: u32,
    pub max_subscriber_queue_bytes: u32,
    pub max_replay_events: u16,
    pub max_replay_bytes: u32,
    pub max_batch_items: u16,
    pub max_batch_cost: u16,
    pub batch_workspace_cost: u16,
    pub batch_window_cost: u16,
    pub batch_output_cost: u16,
    pub batch_input_cost: u16,
    pub batch_frame_cost: u16,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OutputSnapshot {
    pub id: OutputId,
    pub description: String,
    pub make: String,
    pub model: String,
    pub serial_number: String,
    pub physical_size_mm: (i32, i32),
    pub modes: Vec<ModeSnapshot>,
    pub enabled: bool,
    pub powered: bool,
    pub current_mode: ModeSnapshot,
    pub position: (i32, i32),
    pub scale: f64,
    pub transform: Transform,
    pub adaptive_sync_supported: bool,
    pub adaptive_sync_mode: AdaptiveSyncMode,
    pub adaptive_sync: bool,
    pub allow_tearing: bool,
    pub tearing_capability: TearingCapability,
    pub gamma_supported: bool,
    /// the connector advertises HDR10 signalling; says nothing of how the panel shows it
    pub hdr_supported: bool,
    /// the output renders HDR
    pub hdr: bool,
    /// cd/m² SDR white is shown at, present while `hdr` is
    pub sdr_brightness: Option<u16>,
    /// the scanout buffer format, such as `XRGB2101010`, where the backend knows it
    pub scanout_format: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AdaptiveSyncMode {
    Disabled,
    Always,
    OnDemand,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimaryPlane {
    DirectScanout,
    Composited,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorPlane {
    Hardware,
    Software,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FrameClockSnapshot {
    pub output: OutputId,
    pub active: bool,
    pub adaptive_sync: bool,
    pub max_render_time_ns: Option<u64>,
    pub effective_render_time_ns: Option<u64>,
    pub render_deadline_status: RenderDeadlineStatus,
    pub render_deadline_ns: Option<u64>,
    pub delayed_frames: u64,
    pub render_deadline_misses: u64,
    pub refresh_interval_ns: u64,
    pub last_submitted_ns: Option<u64>,
    pub last_presented_ns: Option<u64>,
    pub last_presentation_sequence: Option<u64>,
    pub next_presentation_ns: u64,
    pub callback_sequence: u64,
    pub submissions: u64,
    pub presentations: u64,
    /// primary plane of the last completed native frame
    pub primary_plane: Option<PrimaryPlane>,
    /// cursor of the last completed native frame, if visible on this output
    pub cursor_plane: Option<CursorPlane>,
    /// completed direct scanouts since output registration, available after the first native frame
    pub direct_scanout_frames: Option<u64>,
    pub estimated_cycles: u64,
    pub callbacks_sent: u64,
    pub fifo_barriers_signaled: u64,
    pub commit_timers_signaled: u64,
    pub tearing: TearingFrameSnapshot,
}

/// Atomic async page-flip API capability. Exact frame feasibility is checked separately.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TearingCapability {
    #[default]
    Unknown,
    Unsupported,
    Supported,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentationMode {
    Synchronized,
    Asynchronous,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TearingFallback {
    Disabled,
    Unsupported,
    CapabilityUnavailable,
    AdaptiveSync,
    Hdr,
    Transform,
    Transition,
    Capture,
    Fifo,
    NoFullscreenWindow,
    WindowRule,
    ClientHint,
    Scene,
    HardwareCursor,
    Format,
    Recovery,
    Latched,
    TestRejected,
    CommitRejected,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TearingFrameSnapshot {
    pub candidate: Option<WindowId>,
    pub rule: Option<bool>,
    /// null when the visible surfaces disagree or contribution was not inspected
    pub client_hint_async: Option<bool>,
    pub fallback: Option<TearingFallback>,
    pub requested: Option<PresentationMode>,
    pub submitted: Option<PresentationMode>,
    pub completed: Option<PresentationMode>,
    pub recovery_pending: bool,
    pub async_submissions: u64,
    pub async_completions: u64,
    pub synchronized_fallbacks: u64,
    pub rejected_tests: u64,
    pub rejected_commits: u64,
}

/// Whether a configured native render deadline can currently run.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderDeadlineStatus {
    Disabled,
    Enabled,
    UnsupportedBackend,
    AdaptiveSync,
    Inactive,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModeSnapshot {
    pub size: (i32, i32),
    pub refresh_millihertz: i32,
    pub preferred: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Transform {
    Normal,
    Rotate90,
    Rotate180,
    Rotate270,
    Flipped,
    Flipped90,
    Flipped180,
    Flipped270,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceSnapshot {
    pub id: WorkspaceId,
    pub output: Option<OutputId>,
    pub name: String,
    pub active: bool,
    pub urgent: bool,
    pub layout: LayoutKind,
    pub master_position: MasterPosition,
    /// effective opening preference for ordinary windows on this workspace
    pub open_as_floating: bool,
    /// mapped window IDs owned by this numbered workspace, in creation order
    pub windows: Vec<WindowId>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PointerSnapshot {
    /// global logical coordinate retained by the compositor
    pub x: f64,
    /// global logical coordinate retained by the compositor
    pub y: f64,
    /// containing output, if any active output contains the position
    pub output: Option<OutputId>,
}

/// the seat's current compiled XKB groups, independent of physical device identity
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KeyboardSnapshot {
    pub layouts: Vec<String>,
    /// zero-based index into `layouts`
    pub active_layout: u32,
    pub track_layout: KeyboardTrackLayout,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardTrackLayout {
    Global,
    Window,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpecialWorkspaceSnapshot {
    /// name this special workspace is addressed by
    pub name: String,
    pub visible: bool,
    pub output: Option<OutputId>,
    pub windows: Vec<WindowId>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowSnapshot {
    pub id: WindowId,
    /// ID of the direct managed parent, or null if the parent is absent or unmapped
    pub parent: Option<WindowId>,
    /// opaque ext foreign-toplevel identifier, or null while unavailable
    pub toplevel_identifier: Option<String>,
    pub kind: WindowKind,
    /// PID of the process that opened the Wayland connection, or null if unavailable.
    pub pid: Option<i32>,
    pub title: Option<String>,
    pub app_id: Option<String>,
    pub class: Option<String>,
    pub instance: Option<String>,
    pub sandbox_engine: Option<String>,
    pub sandbox_app_id: Option<String>,
    pub workspace: WorkspaceLocation,
    pub output: Option<OutputId>,
    pub active: bool,
    /// compositor-local settled focus order. Higher values are newer
    pub focus_recency: Option<u64>,
    pub floating: bool,
    /// global logical outer target, including borders but excluding tab chrome and gaps
    pub target_geometry: Option<WindowGeometrySnapshot>,
    /// logical strip position, including rows retained by minimized members
    pub scrolling: Option<WindowScrollingSnapshot>,
    /// logical raw-run membership, including minimized members, not a render sample
    pub group: Option<WindowGroupSnapshot>,
    pub pinned: bool,
    pub maximized: bool,
    pub minimized: bool,
    pub fullscreen: bool,
    pub windowed_fullscreen: bool,
    pub urgent: bool,
    /// the client missed its ping deadline and has not answered since
    pub unresponsive: bool,
    pub idle_inhibit: bool,
    /// temporary user choice, independent of current visibility and other inhibitors
    pub keep_awake: bool,
    pub icon: Option<WindowIconSnapshot>,
}

/// a logical target, independent of animation progress and committed client size
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowGeometrySnapshot {
    /// global logical coordinates, including the scrolling camera offset
    pub position: (i32, i32),
    /// outer logical dimensions, including compositor borders
    pub size: (i32, i32),
}

/// one-based position from the start of the scrolling strip, shared by tabs in one row
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowScrollingSnapshot {
    pub column: usize,
    pub row: usize,
}

/// one window's place in its logical tab group
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowGroupSnapshot {
    pub id: u64,
    pub index: usize,
    pub shown: bool,
    /// Whether this group refuses incoming members.
    pub locked: bool,
}

/// one window's committed `xdg-toplevel-icon-v1` state
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowIconSnapshot {
    pub name: Option<String>,
    pub buffers: Vec<WindowIconBufferSnapshot>,
}

/// one square icon buffer the client declared
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowIconBufferSnapshot {
    pub size: i32,
    pub scale: i32,
    pub retained: bool,
}

/// one icon buffer's pixels, the only wire field that carries image data
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowIconPixelsSnapshot {
    pub window: WindowId,
    pub size: i32,
    pub scale: i32,
    pub format: WindowIconPixelFormat,
    /// `size * size * 4` bytes, row-major, base64 with padding
    pub data: String,
}

/// pixel layout of a [`WindowIconPixelsSnapshot`]
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowIconPixelFormat {
    /// four bytes per pixel in R, G, B, A order, alpha premultiplied
    Rgba8888Premultiplied,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    Xdg,
    X11,
}

/// one live layer-shell root. Popups are intentionally independent and absent
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LayerSnapshot {
    pub id: LayerId,
    pub namespace: String,
    pub layer: LayerKind,
    pub mapped: bool,
    pub requested_output: OutputId,
    pub explicit_output: bool,
    pub output: Option<OutputId>,
    pub geometry: Option<LayerGeometrySnapshot>,
    pub keyboard_interactivity: LayerKeyboardInteractivity,
    pub appearance: LayerAppearanceSnapshot,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerKind {
    Background,
    Bottom,
    Top,
    Overlay,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerKeyboardInteractivity {
    None,
    Exclusive,
    OnDemand,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LayerGeometrySnapshot {
    pub position: (i32, i32),
    pub size: (i32, i32),
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LayerAppearanceSnapshot {
    pub opacity: f32,
    pub blur_policy: LayerBlurPolicy,
    pub blur_mode: LayerBlurMode,
    pub blur_mode_overridden: bool,
    pub blur_ignore_alpha: Option<f32>,
    pub global_blur_enabled: bool,
    pub client_blur_requested: bool,
    pub blur_effect_requested: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerBlurPolicy {
    Inherit,
    Force,
    Veto,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerBlurMode {
    Optimized,
    Scene,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowAppearanceSnapshot {
    pub window: WindowId,
    pub generation: u64,
    /// sealed appearance identity, which can differ from the opening identity
    pub identity: Option<RuleIdentitySnapshot>,
    pub visually_focused: bool,
    pub dragged: bool,
    pub gaming_mode: bool,
    pub opacity: WindowOpacitySnapshot,
    pub blur: WindowBlurSnapshot,
    pub border: WindowBorderSnapshot,
    pub shadow: WindowShadowSnapshot,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowOpacitySnapshot {
    pub focused: f32,
    pub unfocused: f32,
    pub dragged: Option<f32>,
    /// current policy target before animation fades and client alpha
    pub target: f32,
    pub forced_opaque: bool,
    pub dim: f32,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowBlurSnapshot {
    /// null inherits client requests, true forces blur, false vetoes it
    pub rule: Option<bool>,
    pub mode: WindowBlurMode,
    pub global_enabled: bool,
    pub forced: bool,
    /// policy permits client-requested blur, does not assert a client requested it
    pub protocol_allowed: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowBlurMode {
    Optimized,
    Scene,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowBorderSnapshot {
    pub width: u16,
    pub rule_width: Option<u16>,
    /// straight RGBA bytes, at most eight gradient stops
    pub colors: Vec<[u8; 4]>,
    pub angle: u16,
    pub space: GradientSpace,
    pub span: GradientSpan,
    /// null when the mapped window has no current layout target
    pub corner_radius: Option<CornerRadiusSnapshot>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowShadowSnapshot {
    pub rule: Option<bool>,
    pub global_enabled: bool,
    /// null without a layout target; otherwise policy eligibility, not drawn pixels
    pub effective: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowRuleSnapshot {
    pub tearing: Option<bool>,
    pub window: WindowId,
    pub generation: u64,
    pub identity: RuleIdentitySnapshot,
    pub policy: OpeningPolicySnapshot,
    /// numbered workspace whose opening default floated this window, if any
    pub workspace_floating_default: Option<WorkspaceId>,
    /// Automatic grouping preference retained at the opening fence
    pub group_enabled: bool,
    /// original shown member selected at the fence, even after later membership changes
    pub group_after: Option<WindowId>,
    pub matched: Vec<MatchedRuleSnapshot>,
    pub excluded: Vec<ExcludedRuleSnapshot>,
    pub diagnostics: Vec<RuleDiagnostic>,
}

/// one configured rule that accepted this window's opening identity
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MatchedRuleSnapshot {
    pub index: u32,
    pub matcher: RuleMatcherSnapshot,
}

/// one rule whose required predicates accepted but whose exclusion skipped it
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExcludedRuleSnapshot {
    pub index: u32,
    pub exclusion: u32,
    pub matcher: RuleMatcherSnapshot,
}

/// predicates one rule declared
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuleMatcherSnapshot {
    pub require: RulePredicatesSnapshot,
    pub exclude: Vec<RulePredicatesSnapshot>,
}

/// predicates one rule clause declared
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RulePredicatesSnapshot {
    pub backend: Option<RuleBackend>,
    pub app_id: Option<StringMatchSnapshot>,
    pub instance: Option<StringMatchSnapshot>,
    pub sandbox_engine: Option<StringMatchSnapshot>,
    pub sandbox_app_id: Option<StringMatchSnapshot>,
    pub title: Option<StringMatchSnapshot>,
    pub dialog: Option<bool>,
    pub transient: Option<bool>,
    pub at_startup: Option<bool>,
}

/// one bounded string predicate as it was configured
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StringMatchSnapshot {
    pub predicate: RuleStringPredicate,
    pub pattern: String,
    pub ignore_case: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleStringPredicate {
    Exact,
    Prefix,
    Suffix,
    Contains,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuleIdentitySnapshot {
    pub backend: RuleBackend,
    pub app_id: Option<String>,
    pub title: Option<String>,
    pub class: Option<String>,
    pub instance: Option<String>,
    pub sandbox_engine: Option<String>,
    pub sandbox_app_id: Option<String>,
    pub dialog: bool,
    pub transient: bool,
    pub at_startup: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleBackend {
    Xdg,
    Xwayland,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleGroupPolicy {
    Never,
    Join,
    New,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningPolicySnapshot {
    pub workspace: Option<WorkspaceId>,
    pub monitor: Vec<RuleMonitorSelectorSnapshot>,
    pub floating: Option<bool>,
    pub group: Option<RuleGroupPolicy>,
    pub focus: Option<bool>,
    pub decorations: Option<RuleDecorationPreference>,
    pub size: Option<RuleSizeSnapshot>,
    pub position: Option<RulePositionSnapshot>,
    pub maximized: Option<bool>,
    pub fullscreen: Option<bool>,
    pub adaptive_sync: Option<bool>,
    pub stacking: Option<RuleStacking>,
    pub corner_radius: Option<CornerRadiusSnapshot>,
    pub keep_aspect_ratio: Option<bool>,
    pub remember_geometry: Option<bool>,
    pub close_protection_ms: Option<u16>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleDecorationPreference {
    Server,
    Client,
}

/// the selector an opening rule requested, before it was resolved to an output
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuleMonitorSelectorSnapshot {
    Connector {
        connector: OutputId,
    },
    Description {
        make: Option<String>,
        model: Option<String>,
        serial: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CornerRadiusSnapshot {
    pub top_left: u16,
    pub top_right: u16,
    pub bottom_right: u16,
    pub bottom_left: u16,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSizeSnapshot {
    pub width: RuleLengthSnapshot,
    pub height: RuleLengthSnapshot,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuleLengthSnapshot {
    pub value: f64,
    pub unit: RuleLengthUnit,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleLengthUnit {
    Fraction,
    LogicalPixels,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RulePositionSnapshot {
    Anchor(RuleAnchor),
    Coordinates {
        x: RuleLengthSnapshot,
        y: RuleLengthSnapshot,
    },
    AnchoredOffset {
        anchor: RuleAnchor,
        x: RuleLengthSnapshot,
        y: RuleLengthSnapshot,
    },
    Pointer,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleAnchor {
    Center,
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleStacking {
    Normal,
    Above,
    Below,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleDiagnostic {
    WorkspaceMonitorConflict,
    TiledGeometryConflict,
    MaximizedFullscreenConflict,
    MonitorUnavailable,
    GeometryDeferred,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InputSnapshot {
    pub id: InputId,
    pub name: String,
    pub syspath: Option<String>,
    pub capabilities: InputCapabilities,
    pub touchpad: bool,
    pub switches: Vec<SwitchSnapshot>,
    pub matched_selectors: Vec<String>,
    pub supported_settings: Vec<String>,
    pub effective: InputSettings,
    pub unsupported_settings: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchSnapshot {
    pub kind: SwitchKind,
    pub state: SwitchState,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SwitchKind {
    Lid,
    TabletMode,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SwitchState {
    Off,
    On,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InputCapabilities {
    pub keyboard: bool,
    pub pointer: bool,
    pub touch: bool,
    pub tablet_tool: bool,
    pub tablet_pad: bool,
    pub gesture: bool,
    pub switch: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InputSettings {
    pub enabled: Option<InputEnabled>,
    pub tap: Option<bool>,
    pub tap_drag: Option<bool>,
    pub tap_drag_lock: Option<bool>,
    pub tap_button_map: Option<TapButtonMap>,
    pub natural_scroll: Option<bool>,
    pub left_handed: Option<bool>,
    pub middle_emulation: Option<bool>,
    pub disable_while_typing: Option<bool>,
    pub disable_while_trackpointing: Option<bool>,
    pub accel_speed: Option<f64>,
    pub accel_profile: Option<AccelProfile>,
    /// Last applied motion curve; null means a default curve or inactive custom profile.
    pub accel_curve: Option<AccelCurve>,
    /// Last applied scroll curve; null means a default curve or inactive custom profile.
    pub scroll_curve: Option<AccelCurve>,
    pub click_method: Option<ClickMethod>,
    pub scroll_method: Option<ScrollMethod>,
    /// evdev code of the button on_button_down scrolling holds
    pub scroll_button: Option<u32>,
    pub scroll_button_lock: Option<bool>,
    pub scroll_factor: Option<ScrollFactor>,
}

/// libinput send-events mode a device is in
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InputEnabled {
    Enabled,
    Disabled,
    DisabledOnExternalMouse,
}

/// scroll multipliers Sweets applies to one device, one per axis
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScrollFactor {
    pub horizontal: f64,
    pub vertical: f64,
}

/// custom libinput speed function sampled at uniform intervals
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AccelCurve {
    /// sample spacing in device units per millisecond
    pub step: f64,
    /// output speeds at successive sample positions
    pub points: Vec<f64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccelProfile {
    Adaptive,
    Flat,
    Custom,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TapButtonMap {
    Lrm,
    Lmr,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickMethod {
    ButtonAreas,
    Clickfinger,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollMethod {
    None,
    TwoFinger,
    Edge,
    OnButtonDown,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigSnapshot {
    pub path: String,
    pub origin: ConfigOrigin,
    pub generation: u64,
    /// last accepted generation; null while startup is using error defaults
    pub accepted_generation: Option<u64>,
    pub reload_pending: bool,
    pub last_error: Option<String>,
    pub rule_count: u16,
    pub window_rules_changed: bool,
    pub visible_desktop_changed: bool,
    pub sources: Vec<ConfigSourceSnapshot>,
    pub sources_truncated: bool,
    pub failed_sources: Vec<ConfigSourceSnapshot>,
    pub failed_sources_truncated: bool,
    pub watch: ConfigWatchSnapshot,
}

/// settings from the last accepted configuration generation
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigSettingsSnapshot {
    pub accepted_generation: u64,
    /// lowercase SHA-256 of the accepted managed file bytes, or null if absent
    pub managed_revision: Option<String>,
    pub gaps: ConfigGapSettings,
    pub border: ConfigBorderSettings,
    pub shadow: ConfigShadowSettings,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigShadowSettings {
    pub enabled: ConfigSetting<bool>,
    pub range: ConfigSetting<u16>,
    pub floating_only: ConfigSetting<bool>,
    pub color: ConfigSetting<ConfigPaint>,
    /// null when inactive windows use the active paint
    pub color_inactive: ConfigSetting<Option<ConfigPaint>, ConfigPaint>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigBorderSettings {
    pub width: ConfigSetting<u16>,
    pub smart: ConfigSetting<bool>,
    pub focused: ConfigSetting<ConfigPaint>,
    pub unfocused: ConfigSetting<ConfigPaint>,
    pub urgent: ConfigSetting<ConfigPaint>,
    pub unresponsive: ConfigSetting<ConfigPaint>,
    pub pinned: ConfigSetting<Option<ConfigPaint>, ConfigPaint>,
    pub above: ConfigSetting<Option<ConfigPaint>, ConfigPaint>,
    pub captured: ConfigSetting<Option<ConfigPaint>, ConfigPaint>,
}

/// a lowercase RGBA string or a gradient with ordered stops
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ConfigPaint {
    Solid(String),
    Gradient {
        stops: Vec<String>,
        angle: u16,
        space: GradientSpace,
        span: GradientSpan,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientSpace {
    Srgb,
    Linear,
    Oklab,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientSpan {
    Window,
    Monitor,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigGapSettings {
    pub inner: ConfigSetting<u16>,
    pub outer: ConfigSetting<ConfigEdges>,
    pub smart: ConfigSetting<bool>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigEdges {
    pub top: u16,
    pub bottom: u16,
    pub left: u16,
    pub right: u16,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigSetting<T, M = T> {
    pub value: T,
    pub source: ConfigSettingSource,
    pub managed_value: Option<M>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigSettingSource {
    Builtin,
    Installed,
    Managed,
    User,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigSourceSnapshot {
    pub path: String,
    /// canonical target recorded by the loader, not resolved during inspection
    pub canonical: Option<String>,
    pub retry_on_creation: bool,
    pub paths_truncated: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigWatchSnapshot {
    pub coverage: ConfigWatchCoverage,
    /// active stamp safety/recovery interval; null when disabled or updating
    pub poll_interval_seconds: Option<u16>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigWatchCoverage {
    Disabled,
    Updating,
    Unavailable,
    Partial,
    Complete,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigOrigin {
    File,
    MissingDefaults,
    ErrorDefaults,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LockSnapshot {
    pub active: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BackendSnapshot {
    pub kind: String,
    pub rendering_active: bool,
    pub runtime_output_override: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExplicitSyncSnapshot {
    pub supported: bool,
    pub effective: bool,
    pub pending_acquire_waits: u16,
    pub acquire_wait_limit: u16,
    pub waits_registered: u64,
    pub waits_completed: u64,
    pub degraded_failures: u64,
}

/// one listed binding set, in the order its bindings were declared
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BindsSnapshot {
    pub mode: Option<String>,
    pub active_mode: Option<String>,
    pub modes: Vec<String>,
    pub bindings: Vec<BindingSnapshot>,
}

/// one binding as `sweets.bind` would spell it
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BindingSnapshot {
    pub context: BindingContext,
    /// the trigger with MOD resolved, for example SUPER+SHIFT+q
    pub trigger: String,
    pub action: String,
    pub argument: Option<String>,
    pub description: Option<String>,
    pub allow_when_locked: bool,
    pub allow_inhibiting: bool,
    pub allow_extra_modifiers: bool,
    /// resolve keysym triggers in the active group instead of using the Latin fallback
    pub layout_dependent: bool,
    pub all_modes: bool,
    pub repeating: bool,
    pub on: BindingEdge,
    pub cooldown_ms: u16,
}

/// pointer binding eligibility; keyboard bindings always use all
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingContext {
    All,
    Desktop,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingEdge {
    Press,
    Release,
}

/// last published physical device, or none outside an unlocked observation interval
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InputActivitySnapshot {
    /// exact live input ID; descriptive state is fetched with the singular input query
    pub input: Option<InputId>,
}

#[cfg(test)]
mod tests {
    use super::{
        AdaptiveSyncMode, CornerRadiusSnapshot, FrameClockSnapshot, InputCapabilities,
        InputSettings, InputSnapshot, ModeSnapshot, OpeningPolicySnapshot, OutputSnapshot,
        SwitchKind, SwitchSnapshot, SwitchState, Transform,
    };
    use crate::{InputId, OutputId};

    #[test]
    fn window_rule_group_policy_uses_named_values() {
        use super::RuleGroupPolicy;

        for (group, name) in [
            (RuleGroupPolicy::Never, "never"),
            (RuleGroupPolicy::Join, "join"),
            (RuleGroupPolicy::New, "new"),
        ] {
            let policy = OpeningPolicySnapshot {
                group: Some(group),
                ..OpeningPolicySnapshot::default()
            };
            let encoded = serde_json::to_value(&policy).expect("encode policy");
            assert_eq!(encoded["group"], name);
            let decoded: OpeningPolicySnapshot =
                serde_json::from_value(encoded).expect("decode policy");
            assert_eq!(decoded.group, Some(group));
        }
        assert!(serde_json::from_str::<OpeningPolicySnapshot>(r#"{"group":true}"#).is_err());
    }

    #[test]
    fn window_rule_monitor_preferences_round_trip_in_order() {
        let monitor = vec![
            super::RuleMonitorSelectorSnapshot::Connector {
                connector: OutputId("DP-1".to_owned()),
            },
            super::RuleMonitorSelectorSnapshot::Description {
                make: Some("DEL".to_owned()),
                model: Some("Panel".to_owned()),
                serial: None,
            },
        ];
        let policy = OpeningPolicySnapshot {
            monitor,
            ..OpeningPolicySnapshot::default()
        };
        let encoded = serde_json::to_string(&policy).expect("encode preferences");
        let decoded: OpeningPolicySnapshot =
            serde_json::from_str(&encoded).expect("decode preferences");
        assert_eq!(decoded, policy);
        for malformed in [
            r#"{"monitor":{"kind":"connector","connector":"DP-1"}}"#,
            r#"{"monitor":[{"kind":"connector","connector":"DP-1","extra":true}]}"#,
        ] {
            assert!(serde_json::from_str::<OpeningPolicySnapshot>(malformed).is_err());
        }
    }

    #[test]
    fn opening_corner_radius_round_trips_in_css_order() {
        let policy = OpeningPolicySnapshot {
            corner_radius: Some(CornerRadiusSnapshot {
                top_left: 2,
                top_right: 4,
                bottom_right: 6,
                bottom_left: 8,
            }),
            ..OpeningPolicySnapshot::default()
        };
        let encoded = serde_json::to_string(&policy)
            .unwrap_or_else(|error| panic!("opening policy must encode: {error}"));
        assert!(encoded.contains(
            r#""corner_radius":{"top_left":2,"top_right":4,"bottom_right":6,"bottom_left":8}"#
        ));
        let decoded: OpeningPolicySnapshot = serde_json::from_str(&encoded)
            .unwrap_or_else(|error| panic!("opening policy must decode: {error}"));
        assert_eq!(decoded, policy);
        assert!(
            serde_json::from_str::<OpeningPolicySnapshot>(
                r#"{"corner_radius":{"top_left":2,"top_right":4,"bottom_right":6}}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<OpeningPolicySnapshot>(
                r#"{"corner_radius":{"top_left":2,"top_right":4,"bottom_right":6,"bottom_left":8,"middle":1}}"#
            )
            .is_err()
        );
    }

    #[test]
    fn opening_close_protection_survives_the_wire() {
        let policy = OpeningPolicySnapshot {
            close_protection_ms: Some(700),
            ..OpeningPolicySnapshot::default()
        };
        let encoded = serde_json::to_string(&policy).expect("encode policy");
        assert!(encoded.contains("\"close_protection_ms\":700"));
        let decoded: OpeningPolicySnapshot = serde_json::from_str(&encoded).expect("decode policy");
        assert_eq!(decoded, policy);
    }

    #[test]
    fn opening_decoration_preference_survives_the_wire() {
        let policy = OpeningPolicySnapshot {
            decorations: Some(super::RuleDecorationPreference::Client),
            ..OpeningPolicySnapshot::default()
        };
        let encoded = serde_json::to_string(&policy).expect("encode policy");
        assert!(encoded.contains("\"decorations\":\"client\""));
        let decoded: OpeningPolicySnapshot = serde_json::from_str(&encoded).expect("decode policy");
        assert_eq!(decoded, policy);
        assert!(
            serde_json::from_str::<OpeningPolicySnapshot>(r#"{"decorations":"unknown"}"#).is_err()
        );
    }

    #[test]
    fn floating_positions_round_trip_as_typed_ipc_shapes() {
        use super::{RuleAnchor, RuleLengthSnapshot, RuleLengthUnit, RulePositionSnapshot};
        let position = RulePositionSnapshot::AnchoredOffset {
            anchor: RuleAnchor::BottomRight,
            x: RuleLengthSnapshot {
                value: 32.0,
                unit: RuleLengthUnit::LogicalPixels,
            },
            y: RuleLengthSnapshot {
                value: 0.1,
                unit: RuleLengthUnit::Fraction,
            },
        };
        for value in [position, RulePositionSnapshot::Pointer] {
            let json = serde_json::to_string(&value).expect("position should encode");
            let decoded: RulePositionSnapshot =
                serde_json::from_str(&json).expect("position should decode");
            assert_eq!(decoded, value);
        }
        assert_eq!(
            serde_json::to_string(&RulePositionSnapshot::Pointer).expect("pointer should encode"),
            "\"pointer\""
        );
    }

    #[test]
    fn adaptive_sync_state_round_trips_in_output_and_frame_snapshots() {
        let mode = ModeSnapshot {
            size: (2_560, 1_440),
            refresh_millihertz: 143_997,
            preferred: true,
        };
        let output = OutputSnapshot {
            id: OutputId("DP-1".to_owned()),
            description: "Display".to_owned(),
            make: "Example".to_owned(),
            model: "VRR".to_owned(),
            serial_number: "1".to_owned(),
            physical_size_mm: (600, 340),
            modes: vec![mode],
            enabled: true,
            powered: true,
            current_mode: mode,
            position: (0, 0),
            scale: 1.0,
            transform: Transform::Normal,
            adaptive_sync_supported: true,
            adaptive_sync_mode: AdaptiveSyncMode::OnDemand,
            adaptive_sync: true,
            allow_tearing: false,
            tearing_capability: Default::default(),
            gamma_supported: true,
            hdr_supported: true,
            hdr: true,
            sdr_brightness: Some(203),
            scanout_format: Some("ARGB2101010".to_owned()),
        };
        let encoded = serde_json::to_string(&output)
            .unwrap_or_else(|error| panic!("output snapshot must encode: {error}"));
        assert!(encoded.contains(r#""adaptive_sync_mode":"on_demand""#));
        let decoded: OutputSnapshot = serde_json::from_str(&encoded)
            .unwrap_or_else(|error| panic!("output snapshot must decode: {error}"));
        assert_eq!(decoded, output);

        let frame = FrameClockSnapshot {
            output: output.id,
            active: true,
            adaptive_sync: true,
            max_render_time_ns: Some(3_000_000),
            effective_render_time_ns: None,
            render_deadline_status: crate::RenderDeadlineStatus::AdaptiveSync,
            render_deadline_ns: None,
            delayed_frames: 0,
            render_deadline_misses: 0,
            refresh_interval_ns: 6_944_589,
            last_submitted_ns: None,
            last_presented_ns: None,
            last_presentation_sequence: None,
            next_presentation_ns: 6_944_589,
            callback_sequence: 0,
            submissions: 0,
            presentations: 0,
            primary_plane: Some(super::PrimaryPlane::DirectScanout),
            cursor_plane: Some(super::CursorPlane::Hardware),
            direct_scanout_frames: Some(4),
            estimated_cycles: 0,
            callbacks_sent: 0,
            fifo_barriers_signaled: 0,
            tearing: Default::default(),
            commit_timers_signaled: 0,
        };
        let encoded = serde_json::to_string(&frame)
            .unwrap_or_else(|error| panic!("frame snapshot must encode: {error}"));
        assert!(encoded.contains(r#""primary_plane":"direct_scanout""#));
        assert!(encoded.contains(r#""cursor_plane":"hardware""#));
        let decoded: FrameClockSnapshot = serde_json::from_str(&encoded)
            .unwrap_or_else(|error| panic!("frame snapshot must decode: {error}"));
        assert_eq!(decoded, frame);
    }

    #[test]
    fn input_switch_state_round_trips_with_typed_wire_names() {
        let snapshot = InputSnapshot {
            id: InputId("event-lid".to_owned()),
            name: "Lid Switch".to_owned(),
            syspath: None,
            capabilities: InputCapabilities {
                keyboard: false,
                pointer: false,
                touch: false,
                tablet_tool: false,
                tablet_pad: false,
                gesture: false,
                switch: true,
            },
            touchpad: false,
            switches: vec![SwitchSnapshot {
                kind: SwitchKind::Lid,
                state: SwitchState::On,
            }],
            matched_selectors: Vec::new(),
            supported_settings: Vec::new(),
            effective: InputSettings::default(),
            unsupported_settings: Vec::new(),
            warnings: Vec::new(),
        };
        let encoded = serde_json::to_string(&snapshot)
            .unwrap_or_else(|error| panic!("switch snapshot must encode: {error}"));
        assert!(encoded.contains(r#""kind":"lid""#));
        assert!(encoded.contains(r#""state":"on""#));
        let decoded: InputSnapshot = serde_json::from_str(&encoded)
            .unwrap_or_else(|error| panic!("switch snapshot must decode: {error}"));
        assert_eq!(decoded, snapshot);
    }
}
