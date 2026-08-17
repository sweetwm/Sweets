//! Bounded loading and owned configuration types for Sweets

mod animation;
mod animation_lua;
mod appearance;
mod binding;
mod binding_emergency;
mod binding_key;
mod binding_lua;
mod blur;
mod blur_lua;
mod border;
mod border_lua;
mod cursor;
mod cursor_lua;
mod error;
mod gaps;
mod gaps_lua;
mod include;
mod input;
mod input_lua;
mod layer_rule;
mod layer_rule_lua;
mod layout_style;
mod layout_style_lua;
mod limits;
mod loader;
mod lua;
mod model;
mod notify;
mod notify_lua;
mod output;
mod output_lua;
mod pointer;
mod pointer_lua;
mod popup_lua;
mod rule;
mod rule_lua;
mod session;
mod session_lua;
mod source;
mod special;
mod special_lua;
mod switch;
mod switch_lua;
mod window;
mod window_lua;

pub use animation::{
    ANIMATION_DURATION_MAX_MS, AnimationCurve, AnimationDuration, AnimationSpec, AnimationsConfig,
    SpecialWorkspaceAnimationSpec, WindowAnimationDirection, WindowAnimationDistance,
    WindowAnimationScale, WindowAnimationSpec, WindowAnimationType, WindowOpenAnimationSpec,
    WorkspaceAnimationDirection, WorkspaceAnimationSpec,
};
pub use appearance::{
    AppearancePolicy, PopupAppearance, PopupAppearancePolicy, ViewAppearance, ViewOpacity,
    resolve_view_appearance,
};
pub use binding::{
    BindingAction, BindingKey, BindingModifiers, CycleDirection, DirectCommand, Direction,
    KeyBinding, LayoutResetScope, ModKey, ResizeAxis, ResizeDirection,
};
pub use blur::{BlurConfig, BlurMode, BlurNoise, BlurStrength};
pub use border::BorderConfig;
pub use cursor::CursorConfig;
pub use error::{ConfigError, ConfigErrorKind};
pub use gaps::GapsConfig;
pub use input::{
    AccelProfile, AccelSpeed, InputConfig, InputRule, InputSelector, InputSettings,
    ResolvedInputConfig,
};
pub use layer_rule::{
    BlurIgnoreAlpha, LAYER_RULE_AGGREGATE_BYTES, LAYER_RULE_LIMIT, LayerAppearance, LayerIdentity,
    LayerKind, LayerRule, LayerRuleMatcher, resolve_layer_appearance,
};
pub use layout_style::{
    LayoutBorderStyleConfig, LayoutGapsStyleConfig, LayoutStyleConfig, LayoutStylesConfig,
    LayoutWindowStyleConfig,
};
pub use loader::{
    ConfigLoad, ConfigLoadAttempt, ConfigOrigin, load_explicit, load_explicit_attempt, load_source,
    load_user, load_user_attempt, resolve_user_path, resolve_watch_paths,
};
pub use model::{
    Config, DEFAULT_WORKSPACE_COUNT, GeneralConfig, KeyboardConfig, LayoutConfig, LayoutKind,
    MasterPosition, NewWindowPlacement, ReorderRatio, Rgba, WORKSPACE_COUNT_MAX,
    WindowRuleDeprecation, WorkspaceMode, XWaylandConfig,
};
pub use notify::NotifyConfig;
pub use output::{
    AdaptiveSyncMode, FRACTIONAL_SCALE_DENOMINATOR, MonitorMode, MonitorRule, MonitorScale,
    MonitorTransform, RefreshRate, WorkspaceRule,
};
pub use pointer::{FollowFocusBehavior, PointerConfig};
pub use rule::{
    OpeningPolicy, RuleLength, RuleMatcher, RulePosition, RuleResolutionError, RuleSize,
    ViewBackend, ViewIdentity, WINDOW_RULE_AGGREGATE_BYTES, WINDOW_RULE_GEOMETRY_MAX,
    WINDOW_RULE_LIMIT, WindowAnchor, WindowRule, WindowStacking, resolve_opening_policy,
};
pub use session::EnvironmentVariable;
pub use source::{
    CONFIG_INCLUDE_DEPTH_LIMIT, CONFIG_SOURCE_AGGREGATE_BYTES, CONFIG_SOURCE_FILE_LIMIT,
    ConfigSource, ConfigSourceGraph,
};
pub use special::SpecialConfig;
pub use switch::{SwitchBinding, SwitchTrigger};
pub use window::{CornerRadius, WindowConfig};
