use serde::{Deserialize, Serialize};

use crate::{
    AdaptiveSyncMode, BackendSnapshot, ConfigOrigin, ExplicitSyncSnapshot, ModeSnapshot, Transform,
    XWaylandRuntimeState,
};

/// bounds driver/OS strings, independently of ordinary application metadata
pub const MAX_SYSTEM_INFO_STRING_BYTES: usize = 128;
pub const MAX_SYSTEM_INFO_GPUS: usize = 16;
pub const MAX_SYSTEM_INFO_FEATURES: usize = 32;

/// a public-issue report. Deliberately excludes paths, serials and client identity
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SystemInfoSnapshot {
    pub build: BuildInfo,
    pub os: OsInfo,
    /// absent for `sweets --system-info`, which does not connect to a session
    pub runtime: Option<SystemRuntimeInfo>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BuildInfo {
    pub version: String,
    pub revision: Option<String>,
    /// unknown for archives/packages without trustworthy source provenance
    pub modified: Option<bool>,
    pub profile: String,
    pub target: String,
    pub rustc: String,
    pub protocol_version: u16,
    pub smithay_revision: String,
    pub smithay_features: Vec<String>,
    pub smithay_features_truncated: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OsInfo {
    pub kernel: String,
    pub kernel_release: String,
    pub architecture: String,
    pub distribution: Option<String>,
    pub distribution_id: Option<String>,
    pub distribution_version: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SystemRuntimeInfo {
    pub backend: BackendSnapshot,
    pub graphics: Vec<GraphicsInfo>,
    pub graphics_truncated: bool,
    pub outputs: Vec<SystemOutputInfo>,
    pub outputs_truncated: bool,
    pub explicit_sync: ExplicitSyncSnapshot,
    pub config: SystemConfigInfo,
    pub xwayland: SystemXWaylandInfo,
}

/// collected once per renderer, not by the observational IPC query
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphicsInfo {
    /// DRM card basename on native, a backend label otherwise. Never a full path
    pub device: String,
    /// outputs rendered and scanned out by this device in the current backend
    pub outputs: Vec<String>,
    pub vendor: Option<String>,
    pub renderer: Option<String>,
    /// full GL version string, including the userspace driver version when supplied
    pub gl_version: Option<String>,
    pub egl_version: String,
    pub software: Option<bool>,
    pub kernel_driver: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SystemOutputInfo {
    pub connector: String,
    pub make: String,
    pub model: String,
    pub enabled: bool,
    pub powered: bool,
    pub current_mode: ModeSnapshot,
    pub scale: f64,
    pub transform: Transform,
    pub hdr_supported: bool,
    pub hdr: bool,
    pub sdr_brightness: Option<u16>,
    pub scanout_format: Option<String>,
    pub adaptive_sync_supported: bool,
    pub adaptive_sync_mode: AdaptiveSyncMode,
    pub adaptive_sync: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SystemConfigInfo {
    pub origin: ConfigOrigin,
    pub generation: u64,
    pub accepted_generation: Option<u64>,
    pub reload_pending: bool,
    /// error text can contain user paths and Lua source; publish only its presence
    pub last_reload_failed: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SystemXWaylandInfo {
    pub configured_enabled: bool,
    pub effective_enabled: bool,
    pub lifecycle: XWaylandRuntimeState,
    pub consecutive_failures: u8,
    pub restart_required: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MAX_OUTPUTS, PROTOCOL_VERSION, Response, ResponseData, encode_response};

    // protect the complete frame budget, including worst-case JSON escaping
    #[test]
    fn maximum_report_fits_the_response_frame() {
        let text = "\u{1}".repeat(MAX_SYSTEM_INFO_STRING_BYTES);
        let graphics = GraphicsInfo {
            device: text.clone(),
            outputs: vec![text.clone(); MAX_OUTPUTS / MAX_SYSTEM_INFO_GPUS],
            vendor: Some(text.clone()),
            renderer: Some(text.clone()),
            gl_version: Some(text.clone()),
            egl_version: text.clone(),
            software: Some(false),
            kernel_driver: Some(text.clone()),
        };
        let output = SystemOutputInfo {
            connector: text.clone(),
            make: text.clone(),
            model: text.clone(),
            enabled: true,
            powered: true,
            current_mode: ModeSnapshot {
                size: (8192, 8192),
                refresh_millihertz: 240_000,
                preferred: true,
            },
            scale: 1.5,
            transform: Transform::Normal,
            hdr_supported: true,
            hdr: true,
            sdr_brightness: Some(100),
            scanout_format: Some(text.clone()),
            adaptive_sync_supported: true,
            adaptive_sync_mode: AdaptiveSyncMode::OnDemand,
            adaptive_sync: true,
        };
        let report = SystemInfoSnapshot {
            build: BuildInfo {
                version: text.clone(),
                revision: Some(text.clone()),
                modified: Some(true),
                profile: text.clone(),
                target: text.clone(),
                rustc: text.clone(),
                protocol_version: PROTOCOL_VERSION,
                smithay_revision: text.clone(),
                smithay_features: vec![text.clone(); MAX_SYSTEM_INFO_FEATURES],
                smithay_features_truncated: true,
            },
            os: OsInfo {
                kernel: text.clone(),
                kernel_release: text.clone(),
                architecture: text.clone(),
                distribution: Some(text.clone()),
                distribution_id: Some(text.clone()),
                distribution_version: Some(text.clone()),
            },
            runtime: Some(SystemRuntimeInfo {
                backend: BackendSnapshot {
                    kind: text,
                    rendering_active: true,
                    runtime_output_override: false,
                },
                graphics: vec![graphics; MAX_SYSTEM_INFO_GPUS],
                graphics_truncated: true,
                outputs: vec![output; MAX_OUTPUTS],
                outputs_truncated: true,
                explicit_sync: ExplicitSyncSnapshot {
                    supported: true,
                    effective: true,
                    pending_acquire_waits: u16::MAX,
                    acquire_wait_limit: u16::MAX,
                    waits_registered: u64::MAX,
                    waits_completed: u64::MAX,
                    degraded_failures: u64::MAX,
                },
                config: SystemConfigInfo {
                    origin: ConfigOrigin::MissingDefaults,
                    generation: u64::MAX,
                    accepted_generation: Some(u64::MAX),
                    reload_pending: true,
                    last_reload_failed: true,
                },
                xwayland: SystemXWaylandInfo {
                    configured_enabled: true,
                    effective_enabled: true,
                    lifecycle: XWaylandRuntimeState::Ready,
                    consecutive_failures: u8::MAX,
                    restart_required: true,
                },
            }),
        };
        let response = Response::success(u64::MAX, ResponseData::SystemInfo(Box::new(report)));
        assert!(
            encode_response(&response).is_ok(),
            "maximum escaped system report exceeds the frame budget"
        );
    }
}
