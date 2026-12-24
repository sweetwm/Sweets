//! bounded loading and owned configuration types for Sweets

mod animation;
mod appearance;
mod background;
mod binding;
pub use background::artwork::BackgroundArtwork;
pub use background::{Background, BackgroundBase, BackgroundBlob, BackgroundRadial};
mod blur;
mod border;
mod border_resize;
mod cursor;
mod edges;
mod error;
mod floating_placement;
mod gaps;
mod gesture;
mod hot_corner;
mod include;
mod input;
mod layer_rule;
mod layout_style;
mod limits;
mod loader;
mod lua;
mod model;
mod notify;
mod origin;
mod output;
mod overview;
mod permission;
mod pointer;
mod recent_windows;
pub use overview::{OverviewConfig, OverviewEmpty, OverviewStyle, OverviewTile};
mod rule;
mod scrolling;
mod tabs;
pub use tabs::{
    NewTabPosition, TabAlign, TabBarAction, TabBarPosition, TabNewWindow, TabSelection, TabsConfig,
};
mod scratchpad;
mod session;
mod settings;
mod shadow;
mod snap;
mod source;
mod special;
mod string_match;
mod style;
mod switch;
mod window;

pub use animation::{
    ANIMATION_DURATION_MAX_MS, ANIMATION_SHADER_MAX_BYTES, AnimationCurve, AnimationDuration,
    AnimationShader, AnimationShaders, AnimationSpec, AnimationsConfig, EDGELESS_DIRECTION,
    LayerAnimationSpec, SlideDistance, SlideOrigin, SpecialWorkspaceAnimationSpec,
    WindowAnimationDirection, WindowAnimationDistance, WindowAnimationFamily, WindowAnimationRule,
    WindowAnimationScale, WindowAnimationSpec, WindowAnimationType, WindowOpenAnimationSpec,
    WorkspaceAnimationDirection, WorkspaceAnimationSpec,
};
pub use appearance::{
    AppearancePolicy, BlockOut, BlockOutFrom, BlockOutStyle, CaptureKind, DimAround, DimState,
    IdleInhibitMode, IdleInhibitState, OpacityState, OpacityStates, PopupAppearance,
    PopupAppearancePolicy, ViewAppearance, ViewDim, ViewOpacity, resolve_view_appearance,
};
pub use binding::{
    BINDING_MODE_LIMIT, Binding, BindingAction, BindingButton, BindingContext, BindingCooldown,
    BindingDescription, BindingHold, BindingKey, BindingKeyCode, BindingLayout, BindingModeIndex,
    BindingModeName, BindingModeSet, BindingModeUnmatched, BindingModifiers, BindingScroll,
    BindingTrigger, BindingsOverlayConfig, ColumnOutputTarget, ColumnSide, ColumnTarget,
    CycleDirection, DEFAULT_BINDING_MODE, DirectCommand, Direction, FloatingGeometryPreset,
    FocusUrgentFallback, FocusWindowMode, GapsTarget, KeyboardLayoutTarget, LaunchOverride,
    LayoutResetScope, MasterCountChange, ModKey, ModeIndicatorConfig, ModeIndicatorPosition,
    MonitorPower, MonitorPowerTarget, QuitMode, RecentWindowsFilter, RecentWindowsScope,
    RecentWindowsSelection, ResizeAxis, ResizeCorner, ResizeDirection, ResizeMode, ScrollDirection,
    StackingToggle,
};
pub use blur::{BlurConfig, BlurFinish, BlurMode, BlurNoise, BlurStrength};
pub use border::{
    BorderConfig, BorderFacts, BorderOverride, BorderPaint, BorderState, BorderWidthOverride,
    GradientSpace, GradientSpan,
};
pub use border_resize::BorderResize;
pub use cursor::CursorConfig;
pub use edges::Edges;
pub use error::{ConfigError, ConfigErrorKind};
pub use floating_placement::FloatingPlacement;
pub use gaps::GapsConfig;
pub use gesture::{
    GESTURE_LIMIT, GestureAction, GestureBinding, GestureConfig, GestureDirection, GestureSettings,
};
pub use hot_corner::{Corner, HOT_CORNER_LIMIT, HotCorner, HotCornerConfig};
pub use input::{
    AccelCurve, AccelProfile, AccelSpeed, ClickMethod, InputConfig, InputEnabled, InputRule,
    InputSelector, InputSettings, ResolvedInputConfig, ScrollAxisFactor, ScrollButton,
    ScrollFactor, ScrollMethod, TapButtonMap,
};
pub use layer_rule::{
    BlurIgnoreAlpha, LAYER_RULE_AGGREGATE_BYTES, LAYER_RULE_EXCLUDE_LIMIT, LAYER_RULE_LIMIT,
    LayerAnimationFamily, LayerAnimationOverride, LayerAppearance, LayerIdentity, LayerKind,
    LayerRule, LayerRuleMatcher, LayerRulePredicates, resolve_layer_appearance,
};
pub use layout_style::LayoutStylesConfig;
pub use loader::{
    ConfigLoad, ConfigLoadAttempt, ConfigOrigin, load_explicit, load_explicit_attempt,
    load_explicit_attempt_for, load_explicit_for, load_managed_attempt_for, load_source,
    load_source_for, load_user, load_user_attempt, load_user_attempt_for, load_user_for,
    resolve_user_path, resolve_watch_paths,
};
pub use model::{
    Config, DEFAULT_WORKSPACE_COUNT, ExitCoverOnOpen, FLOATING_STEP_MAX, FLOATING_STEP_MIN,
    GAPS_STEP_MAX, GAPS_STEP_MIN, GeneralConfig, KeyboardConfig, KeyboardTrackLayout, LayoutConfig,
    LayoutKind, LidSwitch, MasterCount, MasterPosition, MaximizeMode, NativeRenderConfig,
    NewWindowPlacement, PowerKey, QUIT_TIMEOUT_MAX_SECS, RenderUnfocusedFps, ReorderRatio, Rgba,
    SpawnOrigin, WORKSPACE_COUNT_MAX, WindowRuleDeprecation, WorkspaceMode,
    WorkspaceShownElsewhere, XWaylandConfig,
};

/// backend whose binding modifier should be resolved while loading config
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ConfigBackend {
    /// Sweets runs inside another compositor.
    Nested,
    /// Sweets owns physical outputs.
    #[default]
    Native,
    /// Sweets renders into offscreen test outputs.
    Headless,
}
pub use notify::{NotifyConfig, NotifyPosition};
pub use output::{
    AdaptiveSyncMode, FRACTIONAL_SCALE_DENOMINATOR, MaxRenderTime, MonitorAlignment,
    MonitorDescription, MonitorIdentity, MonitorMode, MonitorModeRequest, MonitorPosition,
    MonitorRule, MonitorScale, MonitorScaleRequest, MonitorSelector, MonitorTransform, RefreshRate,
    RgbRange, SdrBrightness, WorkspaceLayoutOverride, WorkspaceRule, applicable_monitor_rule,
    resolve_monitor_preference,
};
pub use permission::{
    PERMISSION_RULE_LIMIT, PermissionMode, PermissionPolicy, PermissionProtocol, PermissionRule,
    PermissionSet,
};
pub use pointer::{FollowFocusBehavior, PointerConfig};
pub use recent_windows::{RecentWindowsConfig, RecentWindowsStyle};
pub use rule::PinchFactor;
pub use rule::{
    CLOSE_PROTECTION_MAX_MS, DecorationPreference, OnActivate, OpeningPolicy, RuleLength,
    RuleMatcher, RulePosition, RulePredicates, RuleResolutionError, RuleSize, SandboxIdentity,
    ViewBackend, ViewIdentity, WINDOW_RULE_AGGREGATE_BYTES, WINDOW_RULE_EXCLUDE_LIMIT,
    WINDOW_RULE_GEOMETRY_MAX, WINDOW_RULE_LIMIT, WindowAnchor, WindowGroupRule, WindowRule,
    WindowStacking, resolve_opening_policy, resolve_tearing,
};
pub use scratchpad::{MAX_SCRATCHPADS, ScratchpadAction, ScratchpadConfig, ScratchpadName};
pub use scrolling::{
    ColumnWidth, ColumnWidthPresets, NarrowStrip, ScrollingConfig, ScrollingFocus,
    ScrollingOverride, SingleColumn, StripDirection, StripDirectionPreference,
};
pub use session::EnvironmentVariable;
pub use settings::{
    BorderSettingsMetadata, ConfigLayer, SettingMetadata, SettingsMetadata, ShadowSettingsMetadata,
};
pub use shadow::{ShadowConfig, ShadowOffset, ShadowPower, ShadowRange, ShadowScale};
pub use snap::SnapConfig;
pub use source::{
    CONFIG_INCLUDE_DEPTH_LIMIT, CONFIG_SOURCE_AGGREGATE_BYTES, CONFIG_SOURCE_FILE_LIMIT,
    ConfigSource, ConfigSourceGraph,
};
pub use special::{MAX_SPECIAL_WORKSPACES, SpecialConfig, SpecialName, SpecialViewAction};
pub use string_match::{StringMatch, StringPredicate};
pub use style::{BorderStyleOverride, GapsStyleOverride, StyleOverride, WindowStyleOverride};
pub use switch::{SwitchBinding, SwitchTrigger};
pub use window::{CornerRadius, ModalParentConfig, ModalParentFocus, WindowConfig};

/// describes supported Lua fields and built-in defaults without reading configuration files
pub fn config_schema(sweets_version: &str) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "sweets_version": sweets_version,
        "tables": {
            (border::lua::TABLE): border::lua::schema(),
            (gaps::lua::TABLE): gaps::lua::schema(),
            (shadow::lua::TABLE): shadow::lua::schema(),
        },
    })
}
