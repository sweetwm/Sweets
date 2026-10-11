//! `SWEETS_DEBUG_FORCE_HDR_RENDER`: the whole HDR render path on named outputs,
//! with no connector colour writes, so the SDR monitor shows white as mid-grey
//!
//! It exists to test HDR rendering without an HDR monitor. It is read once from
//! the environment, never from Lua, so a normal session cannot enter it.

use tracing::warn;

const VARIABLE: &str = "SWEETS_DEBUG_FORCE_HDR_RENDER";

/// connector names listed in the environment
pub(super) fn outputs() -> Vec<String> {
    match std::env::var(VARIABLE) {
        Ok(value) => parse(&value),
        Err(std::env::VarError::NotPresent) => Vec::new(),
        Err(error) => {
            warn!(variable = VARIABLE, %error, "ignoring an unreadable HDR debug variable");
            Vec::new()
        }
    }
}

fn parse(value: &str) -> Vec<String> {
    let mut names = value
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    names.sort_unstable();
    names.dedup();
    names
}

/// a typo in the variable would otherwise leave a debug session silently in SDR
pub(super) fn warn_unmatched(forced: &[String], active: &[&str]) {
    for name in forced {
        if !active.contains(&name.as_str()) {
            warn!(
                variable = VARIABLE,
                output = name,
                "HDR debug output matches no active output"
            );
        }
    }
}
