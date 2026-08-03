//! Bounded loading and owned configuration types for Sweets

mod binding;
mod binding_emergency;
mod binding_key;
mod binding_lua;
mod border;
mod border_lua;
mod cursor;
mod cursor_lua;
mod error;
mod gaps;
mod gaps_lua;
mod input;
mod input_lua;
mod limits;
mod loader;
mod lua;
mod model;
mod output;
mod output_lua;
mod rule;
mod rule_lua;
mod session;
mod session_lua;

pub use binding::{
    BindingAction, BindingKey, BindingModifiers, CycleDirection, DirectCommand, Direction,
    KeyBinding, ModKey, ResizeDirection,
};
pub use border::BorderConfig;
pub use cursor::CursorConfig;
pub use error::{ConfigError, ConfigErrorKind};
pub use gaps::GapsConfig;
pub use input::{
    AccelProfile, AccelSpeed, InputConfig, InputRule, InputSelector, InputSettings,
    ResolvedInputConfig,
};
pub use loader::{
    ConfigLoad, ConfigOrigin, load_explicit, load_source, load_user, resolve_user_path,
    resolve_watch_paths,
};
pub use model::{
    Config, GeneralConfig, KeyboardConfig, LayoutConfig, LayoutKind, Rgba, XWaylandConfig,
};
pub use output::{
    FRACTIONAL_SCALE_DENOMINATOR, MonitorMode, MonitorRule, MonitorScale, MonitorTransform,
    RefreshRate, WorkspaceRule,
};
pub use rule::{
    OpeningPolicy, RuleLength, RuleMatcher, RulePosition, RuleResolutionError, RuleSize,
    ViewBackend, ViewIdentity, WINDOW_RULE_AGGREGATE_BYTES, WINDOW_RULE_GEOMETRY_MAX,
    WINDOW_RULE_LIMIT, WindowAnchor, WindowRule, WindowStacking, resolve_opening_policy,
};
pub use session::EnvironmentVariable;
