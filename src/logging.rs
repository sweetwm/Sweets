use std::error::Error;

use tracing_subscriber::EnvFilter;

/// Smithay reports a GL shader error only through its own log, and a user shader needs it
const DEFAULT_FILTER: &str = "sweets=info,smithay::backend::renderer::gles::shaders=error";

pub fn init() -> Result<(), Box<dyn Error + Send + Sync>> {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init()
}
