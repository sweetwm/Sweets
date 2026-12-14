//! owned wire types for the local Sweets control socket.
//!
//! this crate intentionally has no compositor or Smithay dependency

mod base64;
mod event;
mod geometry;
mod scratchpad;
mod snapshot;
mod system_info;
mod wire;

pub use base64::encode_base64;
pub use geometry::{FloatingPosition, WindowFloatingGeometry};
pub use scratchpad::{
    MAX_SCRATCHPAD_NAME_BYTES, MAX_SCRATCHPADS, ScratchpadHost, ScratchpadSnapshot,
    ScratchpadStartup,
};
pub use system_info::{
    BuildInfo, GraphicsInfo, MAX_SYSTEM_INFO_FEATURES, MAX_SYSTEM_INFO_GPUS,
    MAX_SYSTEM_INFO_STRING_BYTES, OsInfo, SystemConfigInfo, SystemInfoSnapshot, SystemOutputInfo,
    SystemRuntimeInfo, SystemXWaylandInfo,
};

pub use event::{
    ConfigEvent, Event, EventFilter, EventKind, EventReplay, EventReplayQuery, EventResumeAck,
    EventResumeStatus, FocusEvent, InputEvent, LayerEvent, LockEvent, OutputEvent, Subscription,
    SubscriptionAck, WindowEvent, WindowMetadataEvent, WorkspaceEvent,
};
pub use snapshot::{
    AccelCurve, AccelProfile, AdaptiveSyncMode, BackendSnapshot, BindingContext, BindingEdge,
    BindingSnapshot, BindsSnapshot, Capabilities, ClickMethod, ConfigBorderSettings, ConfigEdges,
    ConfigGapSettings, ConfigOrigin, ConfigPaint, ConfigSetting, ConfigSettingSource,
    ConfigSettingsSnapshot, ConfigShadowSettings, ConfigSnapshot, ConfigSourceSnapshot,
    ConfigWatchCoverage, ConfigWatchSnapshot, CornerRadiusSnapshot, CursorPlane,
    ExcludedRuleSnapshot, ExplicitSyncSnapshot, FrameClockSnapshot, GradientSpace, GradientSpan,
    InputActivitySnapshot, InputCapabilities, InputEnabled, InputSettings, InputSnapshot,
    KeyboardSnapshot, KeyboardTrackLayout, LayerAppearanceSnapshot, LayerBlurMode, LayerBlurPolicy,
    LayerGeometrySnapshot, LayerKeyboardInteractivity, LayerKind, LayerSnapshot, LockSnapshot,
    MatchedRuleSnapshot, ModeSnapshot, OpeningPolicySnapshot, OutputSnapshot, PointerSnapshot,
    PresentationMode, PrimaryPlane, RenderDeadlineStatus, RuleAnchor, RuleBackend,
    RuleDecorationPreference, RuleDiagnostic, RuleGroupPolicy, RuleIdentitySnapshot,
    RuleLengthSnapshot, RuleLengthUnit, RuleMatcherSnapshot, RuleMonitorSelectorSnapshot,
    RulePositionSnapshot, RulePredicatesSnapshot, RuleSizeSnapshot, RuleStacking,
    RuleStringPredicate, ScrollFactor, ScrollMethod, SpecialWorkspaceSnapshot, StringMatchSnapshot,
    SwitchKind, SwitchSnapshot, SwitchState, TapButtonMap, TearingCapability, TearingFallback,
    TearingFrameSnapshot, Transform, WindowAppearanceSnapshot, WindowBlurMode, WindowBlurSnapshot,
    WindowBorderSnapshot, WindowGeometrySnapshot, WindowGroupSnapshot, WindowIconBufferSnapshot,
    WindowIconPixelFormat, WindowIconPixelsSnapshot, WindowIconSnapshot, WindowKind,
    WindowOpacitySnapshot, WindowRuleSnapshot, WindowScrollingSnapshot, WindowShadowSnapshot,
    WindowSnapshot, WorkspaceSnapshot,
};
pub use wire::{
    FrameDecoder, FrameError, decode_event, decode_response, encode_event, encode_request,
    encode_response,
};

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u16 = 101;

/// maximum time an interactive window selection may own input
pub const PICK_WINDOW_TIMEOUT_SECS: u64 = 30;
/// bounds both successful and failed configuration-source collections
pub const MAX_CONFIG_SOURCES: usize = 33;
/// leaves room for both source graphs even with worst-case JSON escaping
pub const MAX_CONFIG_SOURCE_PATH_BYTES: usize = 256;
pub const MAX_REQUEST_BYTES: usize = 64 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 256 * 1024;
pub const MAX_EVENT_BYTES: usize = 64 * 1024;
pub const MAX_SUBSCRIBER_QUEUE_BYTES: usize = 64 * 1024;
pub const MAX_REPLAY_EVENTS: usize = 64;
pub const MAX_REPLAY_BYTES: usize = 128 * 1024;
pub const MAX_STRING_BYTES: usize = 512;
pub const MAX_BATCH_ITEMS: usize = 32;
pub const MAX_BATCH_COST: usize = 32;
pub const BATCH_WORKSPACE_COST: usize = 4;
pub const BATCH_WINDOW_COST: usize = 4;
pub const BATCH_OUTPUT_COST: usize = 4;
pub const BATCH_INPUT_COST: usize = 16;
pub const BATCH_FRAME_COST: usize = 1;
pub const MAX_OUTPUTS: usize = 32;
pub const MAX_MODES_PER_OUTPUT: usize = 64;
pub const MAX_WINDOWS: usize = 256;
pub const MAX_LAYERS: usize = 64;
pub const MAX_CAPTURES: usize = 40;
pub const MAX_WORKSPACES: usize = MAX_OUTPUTS * 10 + MAX_WINDOWS;
pub const MAX_INPUTS: usize = 64;
pub const MAX_KEYBOARD_LAYOUTS: usize = 32;
pub const MAX_WINDOW_ICON_BUFFERS: usize = 16;
/// largest icon buffer edge whose pixels one response frame can carry
pub const MAX_WINDOW_ICON_PIXEL_EDGE: i32 = 128;
/// most bindings one listed set carries, the configuration's own limit
pub const MAX_BINDINGS: usize = 256;
pub const MAX_BINDING_MODES: usize = 16;
/// bounds on each listed binding's text, chosen so a full set of escaped
/// entries still fits one response frame
pub const MAX_BINDING_TRIGGER_BYTES: usize = 192;
pub const MAX_BINDING_ARGUMENT_BYTES: usize = 96;
pub const MAX_BINDING_DESCRIPTION_BYTES: usize = 128;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u16,
    pub id: u64,
    pub request: RequestKind,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    Version,
    SystemInfo,
    Outputs,
    Output(OutputId),
    Workspaces,
    Workspace(WorkspaceSelector),
    Pointer,
    Keyboard,
    Batch(BatchQuery),
    ReplayEvents(EventReplayQuery),
    ResumeEvents(EventReplayQuery),
    SpecialWorkspace,
    Scratchpads,
    Scratchpad(String),
    Windows,
    /// Select a managed window without activating it.
    PickWindow,
    /// Wait for managed windows to close before ending the session.
    QuitCloseWindows,
    Layers,
    Captures,
    Window(WindowId),
    WindowRule(WindowId),
    WindowAppearance(WindowId),
    WindowIcon(WindowIconQuery),
    Inputs,
    Input(InputId),
    /// last published physical device in the current observation interval
    InputActivity,
    Frames,
    Frame(OutputId),
    Config,
    ConfigSettings,
    Status,
    Xwayland,
    Binds(BindsQuery),
    Subscribe(Subscription),
    Action(Action),
}

/// selects one binding set to list, the active one when mode is absent
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BindsQuery {
    #[serde(default)]
    pub mode: Option<String>,
}

/// selects one of a window's declared icon buffers
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowIconQuery {
    pub window: WindowId,
    #[serde(default)]
    pub size: Option<i32>,
    #[serde(default)]
    pub scale: Option<i32>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BatchQuery {
    pub items: Vec<BatchQueryItem>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    deny_unknown_fields,
    tag = "type",
    content = "target",
    rename_all = "snake_case"
)]
pub enum BatchQueryItem {
    Window(WindowId),
    Output(OutputId),
    Workspace(WorkspaceSelector),
    Input(InputId),
    Frame(OutputId),
}

impl BatchQueryItem {
    pub const fn cost(&self) -> usize {
        match self {
            Self::Workspace(_) => BATCH_WORKSPACE_COST,
            Self::Window(_) => BATCH_WINDOW_COST,
            Self::Output(_) => BATCH_OUTPUT_COST,
            Self::Input(_) => BATCH_INPUT_COST,
            Self::Frame(_) => BATCH_FRAME_COST,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Close,
    CloseWindow(WindowId),
    /// ends the focused window's process: SIGTERM, then SIGKILL
    ForceClose,
    ForceCloseWindow(WindowId),
    Focus(Direction),
    FocusWindow(WindowId),
    FocusOutput(Direction),
    /// selects the exact live output ID returned by `outputs`
    FocusOutputId(OutputId),
    /// selects a compiled seat layout using a zero-based index or cycle direction
    SetKeyboardLayout(KeyboardLayoutTarget),
    Move(Direction),
    MoveToOutput(Direction),
    MoveToOutputKeepNumber(Direction),
    MoveWindowToOutput(WindowDirection),
    MoveWindowToOutputId(WindowOutput),
    SwitchWorkspace(WorkspaceId),
    /// switches to the next or previous workspace through configured navigation policy
    CycleWorkspace(CycleDirection),
    SwitchToPreviousWorkspace,
    MoveToWorkspace(WorkspaceId),
    MoveWindowToWorkspace(WindowWorkspace),
    /// shows or hides one special workspace. `None` is the default name
    ToggleSpecialWorkspace(Option<String>),
    /// moves the focused window into one special workspace
    MoveToSpecialWorkspace(Option<String>),
    ScratchpadShow(String),
    ScratchpadHide(String),
    ScratchpadToggle(String),
    ScratchpadRelease(String),
    ToggleFloating,
    RaiseFloating,
    LowerFloating,
    SetWindowFloating(WindowFloating),
    /// sets one mapped window's pin without focusing or revealing it
    SetWindowPinned(WindowPinned),
    /// marks or clears urgency without changing focus
    SetWindowUrgent(WindowUrgent),
    /// applies a partial floating preset without changing focus or stacking
    SetWindowFloatingGeometry(WindowFloatingGeometry),
    /// adds or resets one mapped window's temporary idle inhibitor
    WindowKeepAwake(WindowKeepAwake),
    SetWindowMinimized(WindowMinimized),
    SetWindowMaximized(WindowMaximized),
    SetWindowFullscreen(WindowFullscreen),
    ToggleFullscreen,
    /// tells the focused window it is fullscreen without moving it
    ToggleWindowedFullscreen,
    ToggleMaximize,
    Minimize,
    RestoreMinimized,
    SetLayout(LayoutKind),
    CycleLayout(CycleDirection),
    ResetLayout(LayoutResetScope),
    CycleMasterPosition(CycleDirection),
    ResizeFocused(FocusedResize),
    Reload,
    SetGamingMode(bool),
    ToggleGamingMode,
    SetDebugDamage(bool),
    /// selects an exact mode name from the accepted configuration, or `default`.
    SetBindingMode(String),
    ResetBindingMode,
    /// requests Overview's open state without toggling or taking over a swipe
    SetOverview(bool),
    OutputPower(OutputPower),
    /// applies a temporary transform to an exact output without selecting it
    OutputTransform(OutputTransform),
    Quit,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceSelector {
    pub number: WorkspaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<OutputId>,
}

/// Moves one mapped window, optionally asserting an exact workspace owner.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowWorkspace {
    pub window: WindowId,
    pub workspace: WorkspaceId,
    /// exact live output ID; omission keeps the source-relative destination policy
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<OutputId>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowFloating {
    pub window: WindowId,
    pub floating: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowKeepAwake {
    pub window: WindowId,
    pub mode: KeepAwakeMode,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepAwakeMode {
    On,
    Reset,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowPinned {
    pub window: WindowId,
    pub pinned: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowUrgent {
    pub window: WindowId,
    pub urgent: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowMinimized {
    pub window: WindowId,
    pub minimized: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowMaximized {
    pub window: WindowId,
    pub maximized: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowFullscreen {
    pub window: WindowId,
    pub fullscreen: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowDirection {
    pub window: WindowId,
    pub direction: Direction,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowOutput {
    pub window: WindowId,
    pub output: OutputId,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutKind {
    Tile,
    Monocle,
    Centered,
    Grid,
    Columns,
    Deck,
    Dwindle,
    Scrolling,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MasterPosition {
    Left,
    Top,
    Right,
    Bottom,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CycleDirection {
    Next,
    Previous,
}

/// a compiled seat layout, indexed like `KeyboardSnapshot::active_layout`
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardLayoutTarget {
    /// zero-based position in the compiled seat keymap
    Index(u32),
    /// selects the next or previous layout, wrapping at either end
    Cycle(CycleDirection),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutResetScope {
    Current,
    All,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResizeAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResizeDirection {
    Grow,
    Shrink,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FocusedResize {
    pub axis: ResizeAxis,
    pub direction: ResizeDirection,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// runtime transform cleared by the next accepted configuration reload
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OutputTransform {
    pub output: OutputId,
    pub transform: Transform,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OutputPower {
    /// exact active output ID, or `*` for every active output, including powered-off outputs
    pub output: OutputId,
    pub powered: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub version: u16,
    pub id: u64,
    pub outcome: Outcome,
}

impl Response {
    pub fn success(id: u64, value: ResponseData) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            id,
            outcome: Outcome::Success(value),
        }
    }

    pub fn error(id: u64, error: IpcError) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            id,
            outcome: Outcome::Error(error),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "status", content = "value", rename_all = "snake_case")]
pub enum Outcome {
    Success(ResponseData),
    Error(IpcError),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ResponseData {
    Version(Capabilities),
    SystemInfo(Box<SystemInfoSnapshot>),
    Outputs(Vec<OutputSnapshot>),
    Output(OutputSnapshot),
    Workspaces(Vec<WorkspaceSnapshot>),
    Workspace(WorkspaceSnapshot),
    Pointer(PointerSnapshot),
    Keyboard(KeyboardSnapshot),
    Batch(BatchResult),
    ReplayedEvents(EventReplay),
    Resumed(EventResumeAck),
    SpecialWorkspace(Vec<SpecialWorkspaceSnapshot>),
    Scratchpads(Vec<ScratchpadSnapshot>),
    Scratchpad(ScratchpadSnapshot),
    Windows(Vec<WindowSnapshot>),
    PickedWindow(PickedWindow),
    QuitWindows(QuitWindowsOutcome),
    Layers(Vec<LayerSnapshot>),
    Captures(Vec<CaptureSnapshot>),
    Window(Box<WindowSnapshot>),
    WindowRule(Box<WindowRuleSnapshot>),
    WindowAppearance(Box<WindowAppearanceSnapshot>),
    WindowIcon(WindowIconPixelsSnapshot),
    Inputs(Vec<InputSnapshot>),
    Input(Box<InputSnapshot>),
    InputActivity(InputActivitySnapshot),
    Frames(Vec<FrameClockSnapshot>),
    Frame(Box<FrameClockSnapshot>),
    Config(ConfigSnapshot),
    ConfigSettings(Option<Box<ConfigSettingsSnapshot>>),
    Status(StatusSnapshot),
    Xwayland(XWaylandSnapshot),
    Binds(BindsSnapshot),
    Subscribed(SubscriptionAck),
    Action(ActionResult),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureSnapshot {
    pub id: u64,
    pub target: CaptureTarget,
    pub protocol: CaptureProtocol,
    /// Null when the protocol does not signal whether more frames will follow
    pub continuing: Option<bool>,
    /// PID of the Wayland peer that opened the capture
    pub pid: Option<i32>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureTarget {
    Output(OutputId),
    Window(WindowId),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureProtocol {
    ExtImageCopyCapture,
    WlrScreencopy,
}

/// result of one bounded interactive window selection
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    deny_unknown_fields,
    tag = "result",
    content = "window",
    rename_all = "snake_case"
)]
pub enum PickedWindow {
    /// exact mapped window clicked by the user
    Selected(WindowId),
    /// selection ended without a target
    Cancelled,
    /// interactive deadline elapsed
    TimedOut,
}

/// Final result of a polite session quit request.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum QuitWindowsOutcome {
    Quitting,
    TimedOut { remaining: usize },
    Cancelled,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BatchResult {
    /// highest global event sequence synchronized before resolving `items`.
    pub sequence: u64,
    pub items: Vec<BatchItemResult>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BatchItemResult {
    pub query: BatchQueryItem,
    pub outcome: BatchItemOutcome,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(
    deny_unknown_fields,
    tag = "status",
    content = "value",
    rename_all = "snake_case"
)]
pub enum BatchItemOutcome {
    Success(BatchItemData),
    Error(IpcError),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(
    deny_unknown_fields,
    tag = "type",
    content = "data",
    rename_all = "snake_case"
)]
pub enum BatchItemData {
    Window(Box<WindowSnapshot>),
    Output(OutputSnapshot),
    Workspace(WorkspaceSnapshot),
    Input(Box<InputSnapshot>),
    Frame(Box<FrameClockSnapshot>),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StatusSnapshot {
    pub locked: LockSnapshot,
    pub backend: BackendSnapshot,
    pub explicit_sync: ExplicitSyncSnapshot,
    pub gaming_mode: bool,
    pub overview: OverviewSnapshot,
    /// enabled output selected for actions, even when empty or powered off
    pub selected_output: Option<OutputId>,
    /// whether the focused surface currently inhibits ordinary keyboard shortcuts
    pub shortcuts_inhibited: bool,
    /// active binding mode, absent while the default set is active
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding_mode: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OverviewSnapshot {
    /// requested state, which can differ from the closing presentation
    pub open: bool,
    /// whether Overview still withholds ordinary client input
    pub owns_input: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct XWaylandSnapshot {
    pub lifecycle: XWaylandRuntimeState,
    pub configured_enabled: bool,
    pub effective_enabled: bool,
    pub display: Option<String>,
    pub generation: u64,
    pub consecutive_failures: u8,
    pub failure_limit: u8,
    pub retry_delay_ms: Option<u64>,
    pub stable_reset_ms: u64,
    pub stale_display: bool,
    pub restart_required: bool,
    pub managed_windows: u16,
    pub pending_windows: u16,
    pub unmanaged_windows: u16,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum XWaylandRuntimeState {
    Disabled,
    Starting,
    ReadyToStartXwm,
    Ready,
    Backoff,
    Unavailable,
    Stopping,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ActionResult {
    pub changed: bool,
    pub message: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct IpcError {
    pub code: ErrorCode,
    pub message: String,
}

impl IpcError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidFrame,
    InvalidRequest,
    UnsupportedVersion,
    LimitExceeded,
    Locked,
    NotFound,
    Ambiguous,
    TooOld,
    Unavailable,
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidFrame => "invalid_frame",
            Self::InvalidRequest => "invalid_request",
            Self::UnsupportedVersion => "unsupported_version",
            Self::LimitExceeded => "limit_exceeded",
            Self::Locked => "locked",
            Self::NotFound => "not_found",
            Self::Ambiguous => "ambiguous",
            Self::TooOld => "too_old",
            Self::Unavailable => "unavailable",
            Self::Internal => "internal",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct OutputId(pub String);

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct InputId(pub String);

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct WorkspaceId(pub u8);

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceLocation {
    Numbered(WorkspaceId),
    /// a named special workspace collection
    Special(String),
    /// one named floating tool, independent of special workspaces
    Scratchpad(String),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct WindowId(pub u64);

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct LayerId(pub u64);
