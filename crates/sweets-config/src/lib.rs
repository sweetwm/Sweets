//! Bounded loading and owned configuration types for Sweets.

mod error;
mod limits;
mod loader;
mod lua;
mod model;

pub use error::{ConfigError, ConfigErrorKind};
pub use loader::{
    ConfigLoad, ConfigOrigin, load_explicit, load_source, load_user, resolve_user_path,
};
pub use model::{Config, GeneralConfig, KeyboardConfig, LayoutConfig, Rgba};
