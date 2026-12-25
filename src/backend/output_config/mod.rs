mod panel;
mod resolution;
mod scale;

use std::{error::Error, fmt};

pub(crate) use panel::{PanelOutcome, PanelPolicy, PanelState, apply_panel_policy};
pub(crate) use resolution::{
    ConnectedOutput, OutputIdentity, ResolvedOutputs, log_monitor_resolution,
    resolve_monitor_rules, startup_focus_output,
};

const REFRESH_TOLERANCE_MILLIHERTZ: i32 = 500;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AdvertisedMode {
    pub(crate) size: (i32, i32),
    pub(crate) refresh_millihertz: i32,
    pub(crate) preferred: bool,
}

impl AdvertisedMode {
    fn same_timing(self, other: Self) -> bool {
        self.size == other.size && self.refresh_millihertz == other.refresh_millihertz
    }
}

/// the distinct modes in advertised order, at most `limit`, and how many were cut.
/// Kernel lists repeat a mode per aspect ratio, and long ones end with the smallest
/// modes, so the cut drops the last ones but never a preferred or the current mode
pub(crate) fn listed_modes(
    modes: &[AdvertisedMode],
    current: AdvertisedMode,
    limit: usize,
) -> (Vec<AdvertisedMode>, usize) {
    let mut listed: Vec<AdvertisedMode> = Vec::with_capacity(modes.len());
    for mode in modes {
        match listed.iter_mut().find(|known| known.same_timing(*mode)) {
            Some(known) => known.preferred |= mode.preferred,
            None => listed.push(*mode),
        }
    }
    let cut = listed.len().saturating_sub(limit);
    for _ in 0..cut {
        let last = listed
            .iter()
            .rposition(|mode| !mode.preferred && !mode.same_timing(current))
            .unwrap_or(listed.len() - 1);
        listed.remove(last);
    }
    (listed, cut)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutputHeadSnapshot {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) make: String,
    pub(crate) model: String,
    pub(crate) serial_number: String,
    pub(crate) physical_size_mm: (i32, i32),
    pub(crate) modes: Vec<AdvertisedMode>,
    pub(crate) enabled: bool,
    pub(crate) powered: bool,
    pub(crate) current_mode: AdvertisedMode,
    pub(crate) position: (i32, i32),
    pub(crate) scale: sweets_config::MonitorScale,
    pub(crate) transform: sweets_config::MonitorTransform,
    pub(crate) adaptive_sync_supported: bool,
    pub(crate) adaptive_sync_mode: sweets_config::AdaptiveSyncMode,
    pub(crate) allow_tearing: bool,
    pub(crate) tearing_capability: sweets_ipc::TearingCapability,
    pub(crate) max_render_time: Option<sweets_config::MaxRenderTime>,
    pub(crate) adaptive_sync: bool,
    pub(crate) rgb_range: sweets_config::RgbRange,
    pub(crate) gamma_size: Option<u32>,
    pub(crate) hdr_supported: bool,
    /// whether the output renders HDR, signalled or not
    pub(crate) hdr: bool,
    /// whether the connector is told to expect HDR10; the debug render sets only `hdr`
    pub(crate) hdr_signalling: bool,
    /// what an HDR output can show, from its EDID or synthetic; `None` while SDR
    pub(crate) color_volume: Option<crate::color::description::TargetVolume>,
    pub(crate) sdr_brightness: sweets_config::SdrBrightness,
    /// the scanout buffer format, where the backend knows it
    pub(crate) scanout_format: Option<smithay::backend::allocator::Fourcc>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DesiredOutputState {
    pub(crate) name: String,
    pub(crate) enabled: bool,
    /// a panel built into the machine, which the lid can cover
    pub(crate) internal: bool,
    pub(crate) mode: AdvertisedMode,
    pub(crate) scale: sweets_config::MonitorScale,
    pub(crate) transform: sweets_config::MonitorTransform,
    pub(crate) adaptive_sync_supported: bool,
    pub(crate) adaptive_sync_mode: sweets_config::AdaptiveSyncMode,
    pub(crate) allow_tearing: bool,
    pub(crate) max_render_time: Option<sweets_config::MaxRenderTime>,
    pub(crate) rgb_range: sweets_config::RgbRange,
    pub(crate) hdr_supported: bool,
    pub(crate) hdr: bool,
    pub(crate) sdr_brightness: sweets_config::SdrBrightness,
    /// this output's complete paint; `general.background` applies when absent
    pub(crate) background: Option<sweets_config::Background>,
    logical_size: (i32, i32),
}

impl DesiredOutputState {
    pub(crate) fn logical_size(&self) -> (i32, i32) {
        self.logical_size
    }

    pub(crate) fn smithay_scale(&self) -> smithay::output::Scale {
        smithay::output::Scale::Fractional(self.scale.as_f64())
    }

    pub(crate) fn smithay_transform(&self) -> smithay::utils::Transform {
        smithay_transform(self.transform)
    }

    pub(crate) fn initial_adaptive_sync_enabled(&self) -> bool {
        self.adaptive_sync_mode == sweets_config::AdaptiveSyncMode::Always
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum OutputConfigError {
    DuplicateOutput(String),
    NoModes(String),
    UnsupportedMode {
        output: String,
        size: (u16, u16),
    },
    UnsupportedRefresh {
        output: String,
        size: (u16, u16),
        refresh_millihertz: i32,
    },
    LogicalSizeOverflow(String),
    UnsupportedAdaptiveSync(String),
    UnsupportedRgbRange(String),
    UnsupportedHdr(String),
    /// `SWEETS_DEBUG_FORCE_HDR_RENDER` already owns this output
    HdrDebugRender(String),
    RenderTimeTooLong(String),
    AllConnectedDisabled,
}

impl fmt::Display for OutputConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RenderTimeTooLong(output) => write!(
                formatter,
                "monitor max_render_time exceeds the selected refresh interval on `{output}`"
            ),
            Self::DuplicateOutput(output) => {
                write!(formatter, "connected output name `{output}` is not unique")
            }
            Self::NoModes(output) => {
                write!(
                    formatter,
                    "connected output `{output}` has no advertised modes"
                )
            }
            Self::UnsupportedMode { output, size } => write!(
                formatter,
                "output `{output}` does not advertise mode {}x{}",
                size.0, size.1
            ),
            Self::UnsupportedRefresh {
                output,
                size,
                refresh_millihertz,
            } => write!(
                formatter,
                "output `{output}` does not advertise {}x{} within 0.5 Hz of {:.3} Hz",
                size.0,
                size.1,
                f64::from(*refresh_millihertz) / 1_000.0
            ),
            Self::LogicalSizeOverflow(output) => write!(
                formatter,
                "output `{output}` has a transformed logical size outside signed 32-bit bounds"
            ),
            Self::UnsupportedAdaptiveSync(output) => {
                write!(
                    formatter,
                    "output `{output}` does not support adaptive sync"
                )
            }
            Self::UnsupportedRgbRange(output) => {
                write!(
                    formatter,
                    "output `{output}` does not expose a configurable RGB range"
                )
            }
            Self::UnsupportedHdr(output) => {
                write!(
                    formatter,
                    "output `{output}` does not support HDR10 signalling"
                )
            }
            Self::HdrDebugRender(output) => write!(
                formatter,
                "output `{output}` is listed in SWEETS_DEBUG_FORCE_HDR_RENDER and cannot also enable hdr"
            ),
            Self::AllConnectedDisabled => {
                write!(
                    formatter,
                    "monitor rules would disable every connected output"
                )
            }
        }
    }
}

impl Error for OutputConfigError {}

pub(crate) fn resolve_desired_outputs(
    outputs: &[ConnectedOutput],
    rules: &[sweets_config::MonitorRule],
    policy: PanelPolicy,
) -> Result<ResolvedOutputs, OutputConfigError> {
    let resolved = resolve_monitor_rules(outputs, rules);
    let mut desired = outputs
        .iter()
        .map(|output| resolve_output(output, rule_for(&resolved, &output.name)))
        .collect::<Result<Vec<_>, _>>()?;
    desired.sort_by(|first, second| first.name.cmp(&second.name));
    let panels = apply_lid_policy(&mut desired, policy);
    if let Some(duplicate) = desired
        .windows(2)
        .find(|pair| pair[0].name == pair[1].name)
        .map(|pair| pair[0].name.clone())
    {
        return Err(OutputConfigError::DuplicateOutput(duplicate));
    }
    if !desired.is_empty() && desired.iter().all(|output| !output.enabled) {
        return Err(OutputConfigError::AllConnectedDisabled);
    }
    Ok(ResolvedOutputs {
        desired,
        rules: resolved,
        panels,
    })
}

/// takes the internal panels out of the resolved set while the lid is shut
fn apply_lid_policy(desired: &mut [DesiredOutputState], policy: PanelPolicy) -> PanelOutcome {
    let mut states = desired
        .iter()
        .map(|output| PanelState {
            internal: output.internal,
            enabled: output.enabled,
        })
        .collect::<Vec<_>>();
    let outcome = apply_panel_policy(policy, &mut states);
    for (output, state) in desired.iter_mut().zip(states) {
        output.enabled = state.enabled;
    }
    outcome
}

fn resolve_output(
    output: &ConnectedOutput,
    rule: Option<&sweets_config::MonitorRule>,
) -> Result<DesiredOutputState, OutputConfigError> {
    if output.modes.is_empty() {
        return Err(OutputConfigError::NoModes(output.name.clone()));
    }
    let request = rule
        .and_then(sweets_config::MonitorRule::mode)
        .unwrap_or_default();
    let configured_size = request.exact();
    let configured_refresh = rule.and_then(|rule| rule.refresh());
    let candidates = output
        .modes
        .iter()
        .copied()
        .filter(|mode| {
            configured_size.is_none_or(|configured| {
                mode.size
                    == (
                        i32::from(configured.width()),
                        i32::from(configured.height()),
                    )
            })
        })
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        let Some(configured) = configured_size else {
            return Err(OutputConfigError::NoModes(output.name.clone()));
        };
        return Err(OutputConfigError::UnsupportedMode {
            output: output.name.clone(),
            size: (configured.width(), configured.height()),
        });
    }
    let mode = if let Some(refresh) = configured_refresh {
        candidates
            .into_iter()
            .filter(|mode| {
                mode.refresh_millihertz.abs_diff(refresh.millihertz())
                    <= REFRESH_TOLERANCE_MILLIHERTZ as u32
            })
            .min_by_key(|mode| {
                (
                    mode.refresh_millihertz.abs_diff(refresh.millihertz()),
                    !mode.preferred,
                )
            })
            .ok_or_else(|| OutputConfigError::UnsupportedRefresh {
                output: output.name.clone(),
                size: configured_size
                    .map(|mode| (mode.width(), mode.height()))
                    .unwrap_or_default(),
                refresh_millihertz: refresh.millihertz(),
            })?
    } else {
        select_ranked_mode(&candidates, request)
            .ok_or_else(|| OutputConfigError::NoModes(output.name.clone()))?
    };
    let scale = match rule.and_then(sweets_config::MonitorRule::scale) {
        Some(sweets_config::MonitorScaleRequest::Fixed(scale)) => scale,
        // omitted means `auto`, so a rule naming only a position keeps it
        Some(sweets_config::MonitorScaleRequest::Auto) | None => {
            scale::guess_monitor_scale(output.physical_size_mm, mode.size)
        }
    };
    let transform = rule.and_then(|rule| rule.transform()).unwrap_or_default();
    let adaptive_sync_mode = rule
        .and_then(sweets_config::MonitorRule::adaptive_sync)
        .unwrap_or_default();
    if adaptive_sync_mode != sweets_config::AdaptiveSyncMode::Disabled
        && !output.adaptive_sync_supported
    {
        return Err(OutputConfigError::UnsupportedAdaptiveSync(
            output.name.clone(),
        ));
    }
    // an explicit `auto` stays valid on a connector without the property: it
    // asks for exactly what such a connector already does
    let rgb_range = rule
        .and_then(sweets_config::MonitorRule::rgb_range)
        .unwrap_or_default();
    if rgb_range != sweets_config::RgbRange::Auto && !output.rgb_range_supported {
        return Err(OutputConfigError::UnsupportedRgbRange(output.name.clone()));
    }
    let hdr = rule
        .and_then(sweets_config::MonitorRule::hdr)
        .unwrap_or(false);
    if hdr && !output.hdr_supported {
        return Err(OutputConfigError::UnsupportedHdr(output.name.clone()));
    }
    let logical_size = logical_output_size(mode.size, scale, transform)
        .ok_or_else(|| OutputConfigError::LogicalSizeOverflow(output.name.clone()))?;
    Ok(DesiredOutputState {
        name: output.name.clone(),
        enabled: rule.and_then(|rule| rule.enabled()).unwrap_or(true),
        internal: output.internal,
        mode,
        scale,
        transform,
        adaptive_sync_supported: output.adaptive_sync_supported,
        adaptive_sync_mode,
        allow_tearing: rule
            .and_then(sweets_config::MonitorRule::allow_tearing)
            .unwrap_or(false),
        max_render_time: rule.and_then(sweets_config::MonitorRule::max_render_time),
        rgb_range,
        hdr_supported: output.hdr_supported,
        hdr,
        sdr_brightness: rule
            .and_then(sweets_config::MonitorRule::sdr_brightness)
            .unwrap_or_default(),
        background: rule
            .and_then(sweets_config::MonitorRule::background)
            .cloned(),
        logical_size,
    })
}

/// ranks the surviving modes the way `request` asks.
///
/// `Exact` still ranks, because a size can be advertised at several refreshes;
/// there it ranks exactly as `Preferred` does, which is what an exact `mode`
/// with no `refresh_hz` used to get.
fn select_ranked_mode(
    candidates: &[AdvertisedMode],
    request: sweets_config::MonitorModeRequest,
) -> Option<AdvertisedMode> {
    use sweets_config::MonitorModeRequest as Request;
    let area = |mode: &AdvertisedMode| i64::from(mode.size.0) * i64::from(mode.size.1);
    match request {
        Request::Highest => candidates
            .iter()
            .copied()
            .max_by_key(|mode| (area(mode), mode.refresh_millihertz)),
        Request::HighestRefresh => candidates
            .iter()
            .copied()
            .max_by_key(|mode| (mode.refresh_millihertz, area(mode))),
        Request::Preferred | Request::Exact(_) => candidates
            .iter()
            .copied()
            .max_by_key(|mode| (mode.preferred, area(mode), mode.refresh_millihertz)),
    }
}

pub(crate) fn logical_output_size(
    physical: (i32, i32),
    scale: sweets_config::MonitorScale,
    transform: sweets_config::MonitorTransform,
) -> Option<(i32, i32)> {
    let units = i64::from(scale.units());
    let denominator = i64::from(sweets_config::FRACTIONAL_SCALE_DENOMINATOR);
    let scaled = |value: i32| {
        let numerator = i64::from(value) * denominator;
        i32::try_from(((numerator + units / 2) / units).max(1)).ok()
    };
    let size = (scaled(physical.0)?, scaled(physical.1)?);
    if transform.swaps_axes() {
        Some((size.1, size.0))
    } else {
        Some(size)
    }
}

pub(crate) fn smithay_transform(
    transform: sweets_config::MonitorTransform,
) -> smithay::utils::Transform {
    use smithay::utils::Transform;
    match transform {
        sweets_config::MonitorTransform::Normal => Transform::Normal,
        sweets_config::MonitorTransform::Rotate90 => Transform::_90,
        sweets_config::MonitorTransform::Rotate180 => Transform::_180,
        sweets_config::MonitorTransform::Rotate270 => Transform::_270,
        sweets_config::MonitorTransform::Flipped => Transform::Flipped,
        sweets_config::MonitorTransform::Flipped90 => Transform::Flipped90,
        sweets_config::MonitorTransform::Flipped180 => Transform::Flipped180,
        sweets_config::MonitorTransform::Flipped270 => Transform::Flipped270,
    }
}

/// looks one resolved rule up by connector; every rule here already names one
fn rule_for<'a>(
    rules: &'a [sweets_config::MonitorRule],
    name: &str,
) -> Option<&'a sweets_config::MonitorRule> {
    rules.iter().find(|rule| rule.connector() == Some(name))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::desktop::{OutputPlacementError, OutputPlacementInput, resolve_output_placements};

    use super::{
        AdvertisedMode, ConnectedOutput, OutputConfigError, OutputIdentity, PanelOutcome,
        PanelPolicy, ResolvedOutputs, listed_modes, logical_output_size, resolve_desired_outputs,
    };

    #[test]
    fn listed_modes_merge_duplicates_and_keep_the_current_mode_when_cut() {
        let mode = |width, preferred| AdvertisedMode {
            size: (width, 480),
            refresh_millihertz: 60_000,
            preferred,
        };
        // the repeat carries the preferred flag, as one aspect ratio of a pair can
        let doubled = [mode(900, false), mode(900, true), mode(800, false)];
        assert_eq!(
            listed_modes(&doubled, mode(800, false), 2),
            (vec![mode(900, true), mode(800, false)], 0)
        );

        let long = [
            mode(900, false),
            mode(800, false),
            mode(700, false),
            mode(600, true),
            mode(500, false),
        ];
        assert_eq!(
            listed_modes(&long, mode(500, true), 3),
            (vec![mode(900, false), mode(600, true), mode(500, false)], 2)
        );
    }

    fn modes() -> Vec<AdvertisedMode> {
        vec![
            AdvertisedMode {
                size: (1920, 1080),
                refresh_millihertz: 59_940,
                preferred: true,
            },
            AdvertisedMode {
                size: (1920, 1080),
                refresh_millihertz: 143_997,
                preferred: false,
            },
            AdvertisedMode {
                size: (2560, 1440),
                refresh_millihertz: 59_951,
                preferred: false,
            },
        ]
    }

    fn rules(source: &[u8]) -> Vec<sweets_config::MonitorRule> {
        sweets_config::load_source(Path::new("/test/sweets.lua"), source)
            .map(|config| config.monitor_rules().to_vec())
            .unwrap_or_default()
    }

    fn connected(name: &str, internal: bool) -> ConnectedOutput {
        ConnectedOutput {
            internal,
            physical_size_mm: (0, 0),
            name: name.to_owned(),
            identity: OutputIdentity::default(),
            modes: modes(),
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        }
    }

    #[test]
    fn a_shut_lid_reaches_the_resolved_outputs() {
        let enabled = |resolved: &ResolvedOutputs| {
            resolved
                .desired
                .iter()
                .map(|output| (output.name.clone(), output.enabled))
                .collect::<Vec<_>>()
        };
        let laptop = [connected("eDP-1", true), connected("DP-1", false)];

        let open = resolve_desired_outputs(&laptop, &[], PanelPolicy::Unchanged)
            .expect("an open lid resolves");
        assert_eq!(
            enabled(&open),
            [("DP-1".to_owned(), true), ("eDP-1".to_owned(), true)]
        );

        let shut = resolve_desired_outputs(&laptop, &[], PanelPolicy::DisableInternal)
            .expect("a shut lid resolves");
        assert_eq!(
            enabled(&shut),
            [("DP-1".to_owned(), true), ("eDP-1".to_owned(), false)]
        );
        assert_eq!(shut.panels, PanelOutcome::Disabled);

        // undocked, the panel is all there is and an empty desktop is worse
        let alone = [connected("eDP-1", true)];
        let kept = resolve_desired_outputs(&alone, &[], PanelPolicy::DisableInternal)
            .expect("a shut lid alone resolves");
        assert_eq!(enabled(&kept), [("eDP-1".to_owned(), true)]);
        assert_eq!(kept.panels, PanelOutcome::KeptAsLastOutput);
    }

    #[test]
    fn mode_keywords_rank_the_advertised_list() {
        let connected = vec![ConnectedOutput {
            internal: false,
            physical_size_mm: (0, 0),
            name: "DP-1".to_owned(),
            identity: OutputIdentity::default(),
            modes: modes(),
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        }];
        let selected = |source: &[u8]| {
            resolve_desired_outputs(&connected, &rules(source), PanelPolicy::Unchanged)
                .unwrap_or_default()
                .desired
                .first()
                .map(|output| (output.mode.size, output.mode.refresh_millihertz))
        };

        // the fixture's preferred mode is the smaller 1920x1080 at 60, so each
        // keyword has to disagree with at least one other
        assert_eq!(selected(b""), Some(((1920, 1080), 59_940)));
        assert_eq!(
            selected(br#"sweets.monitor("DP-1", { mode = "preferred" })"#),
            Some(((1920, 1080), 59_940))
        );
        assert_eq!(
            selected(br#"sweets.monitor("DP-1", { mode = "highest" })"#),
            Some(((2560, 1440), 59_951))
        );
        assert_eq!(
            selected(br#"sweets.monitor("DP-1", { mode = "highest_refresh" })"#),
            Some(((1920, 1080), 143_997))
        );
        // an exact size still picks among the refreshes advertised at it
        assert_eq!(
            selected(br#"sweets.monitor("DP-1", { mode = { 1920, 1080 } })"#),
            Some(((1920, 1080), 59_940))
        );
    }

    #[test]
    fn resolution_refresh_enablement_and_no_op_state_resolve_deterministically() {
        let connected = vec![
            ConnectedOutput {
                internal: false,
                physical_size_mm: (0, 0),
                identity: OutputIdentity::default(),
                name: "DP-1".to_owned(),
                modes: modes(),
                adaptive_sync_supported: true,
                rgb_range_supported: false,
                hdr_supported: false,
            },
            ConnectedOutput {
                internal: false,
                physical_size_mm: (0, 0),
                identity: OutputIdentity::default(),
                name: "DP-2".to_owned(),
                modes: modes(),
                adaptive_sync_supported: false,
                rgb_range_supported: false,
                hdr_supported: false,
            },
        ];
        let configured = rules(
            br#"
                sweets.monitor("DP-1", {
                    mode = { 1920, 1080 },
                    refresh_hz = 144,
                    scale = 1.5,
                    transform = "90",
                })
                sweets.monitor("DP-2", { enabled = false })
            "#,
        );
        let first = resolve_desired_outputs(&connected, &configured, PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        let second = resolve_desired_outputs(&connected, &configured, PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert_eq!(first, second);
        assert_eq!(first[0].mode.refresh_millihertz, 143_997);
        assert_eq!(first[0].logical_size(), (720, 1280));
        assert_eq!(
            first[0].adaptive_sync_mode,
            sweets_config::AdaptiveSyncMode::Disabled
        );
        assert!(!first[1].enabled);
    }

    #[test]
    fn unsupported_and_last_disabled_candidates_fail_as_a_unit() {
        let connected = vec![ConnectedOutput {
            internal: false,
            physical_size_mm: (0, 0),
            identity: OutputIdentity::default(),
            name: "DP-1".to_owned(),
            modes: modes(),
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        }];
        let unsupported = rules(br#"sweets.monitor("DP-1", { mode = { 3840, 2160 } })"#);
        assert!(matches!(
            resolve_desired_outputs(&connected, &unsupported, PanelPolicy::Unchanged),
            Err(OutputConfigError::UnsupportedMode { .. })
        ));

        let unsupported_refresh = rules(
            br#"
                sweets.monitor("DP-1", {
                    mode = { 1920, 1080 },
                    refresh_hz = 120,
                })
            "#,
        );
        assert!(matches!(
            resolve_desired_outputs(&connected, &unsupported_refresh, PanelPolicy::Unchanged),
            Err(OutputConfigError::UnsupportedRefresh { .. })
        ));

        let disabled = rules(br#"sweets.monitor("DP-1", { enabled = false })"#);
        assert_eq!(
            resolve_desired_outputs(&connected, &disabled, PanelPolicy::Unchanged),
            Err(OutputConfigError::AllConnectedDisabled)
        );
    }

    #[test]
    fn adaptive_sync_modes_require_connector_capability_and_default_off() {
        let mut connected = vec![ConnectedOutput {
            internal: false,
            physical_size_mm: (0, 0),
            identity: OutputIdentity::default(),
            name: "DP-1".to_owned(),
            modes: modes(),
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        }];
        let requested = rules(br#"sweets.monitor("DP-1", { adaptive_sync = true })"#);
        assert_eq!(
            resolve_desired_outputs(&connected, &requested, PanelPolicy::Unchanged),
            Err(OutputConfigError::UnsupportedAdaptiveSync(
                "DP-1".to_owned()
            ))
        );
        let on_demand = rules(br#"sweets.monitor("DP-1", { adaptive_sync = "on_demand" })"#);
        assert_eq!(
            resolve_desired_outputs(&connected, &on_demand, PanelPolicy::Unchanged),
            Err(OutputConfigError::UnsupportedAdaptiveSync(
                "DP-1".to_owned()
            ))
        );

        connected[0].adaptive_sync_supported = true;
        let enabled = resolve_desired_outputs(&connected, &requested, PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert_eq!(
            enabled[0].adaptive_sync_mode,
            sweets_config::AdaptiveSyncMode::Always
        );
        assert!(enabled[0].initial_adaptive_sync_enabled());
        assert!(enabled[0].adaptive_sync_supported);

        let on_demand = resolve_desired_outputs(&connected, &on_demand, PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert_eq!(
            on_demand[0].adaptive_sync_mode,
            sweets_config::AdaptiveSyncMode::OnDemand
        );
        assert!(!on_demand[0].initial_adaptive_sync_enabled());

        let defaults = resolve_desired_outputs(&connected, &[], PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert_eq!(
            defaults[0].adaptive_sync_mode,
            sweets_config::AdaptiveSyncMode::Disabled
        );
    }

    #[test]
    fn rgb_range_requires_the_connector_property_and_defaults_to_auto() {
        let mut connected = vec![ConnectedOutput {
            internal: false,
            physical_size_mm: (0, 0),
            identity: OutputIdentity::default(),
            name: "DP-1".to_owned(),
            modes: modes(),
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        }];
        let full = rules(br#"sweets.monitor("DP-1", { rgb_range = "full" })"#);
        assert_eq!(
            resolve_desired_outputs(&connected, &full, PanelPolicy::Unchanged),
            Err(OutputConfigError::UnsupportedRgbRange("DP-1".to_owned()))
        );
        let auto = rules(br#"sweets.monitor("DP-1", { rgb_range = "auto" })"#);
        let auto = resolve_desired_outputs(&connected, &auto, PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert_eq!(auto[0].rgb_range, sweets_config::RgbRange::Auto);

        connected[0].rgb_range_supported = true;
        let full = resolve_desired_outputs(&connected, &full, PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert_eq!(full[0].rgb_range, sweets_config::RgbRange::Full);
        // omission is `auto`, not "leave the kernel value alone": KMS keeps the
        // previous session's range, and Sweets must not inherit it.
        let omitted = resolve_desired_outputs(&connected, &[], PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert_eq!(omitted[0].rgb_range, sweets_config::RgbRange::Auto);
    }

    #[test]
    fn hdr_requires_advertised_signalling_and_defaults_to_sdr() {
        let mut connected = vec![ConnectedOutput {
            internal: false,
            physical_size_mm: (0, 0),
            identity: OutputIdentity::default(),
            name: "DP-2".to_owned(),
            modes: modes(),
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        }];
        let hdr = rules(br#"sweets.monitor("DP-2", { hdr = true })"#);
        assert_eq!(
            resolve_desired_outputs(&connected, &hdr, PanelPolicy::Unchanged),
            Err(OutputConfigError::UnsupportedHdr("DP-2".to_owned()))
        );
        let off = rules(br#"sweets.monitor("DP-2", { hdr = false })"#);
        assert!(resolve_desired_outputs(&connected, &off, PanelPolicy::Unchanged).is_ok());

        connected[0].hdr_supported = true;
        let resolved = resolve_desired_outputs(&connected, &hdr, PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert!(resolved[0].hdr);
        // a capable monitor still starts in SDR: HDR is never inferred from the EDID
        let omitted = resolve_desired_outputs(&connected, &[], PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert!(!omitted[0].hdr);
    }

    #[test]
    fn removing_explicit_fields_restores_backend_defaults() {
        let connected = vec![ConnectedOutput {
            internal: false,
            physical_size_mm: (0, 0),
            identity: OutputIdentity::default(),
            name: "DP-1".to_owned(),
            modes: modes(),
            adaptive_sync_supported: true,
            rgb_range_supported: false,
            hdr_supported: false,
        }];
        let explicit = rules(
            br#"
                sweets.monitor("DP-1", {
                    position = { 0, 0 },
                    mode = { 1920, 1080 },
                    refresh_hz = 144,
                    enabled = true,
                })
            "#,
        );
        let configured = resolve_desired_outputs(&connected, &explicit, PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert_eq!(configured[0].mode.refresh_millihertz, 143_997);

        let defaults = resolve_desired_outputs(&connected, &[], PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert_eq!(defaults[0].mode.refresh_millihertz, 59_940);
        assert!(defaults[0].enabled);
        assert_eq!(defaults[0].logical_size(), (1920, 1080));
    }

    #[test]
    fn a_rule_without_scale_keeps_the_automatic_scale() {
        // a 13.3-inch 1080p panel derives 1.25
        let connected = vec![ConnectedOutput {
            internal: false,
            physical_size_mm: (294, 165),
            identity: OutputIdentity::default(),
            name: "DP-1".to_owned(),
            modes: modes(),
            adaptive_sync_supported: true,
            rgb_range_supported: false,
            hdr_supported: false,
        }];
        let scale_for = |source: &[u8]| {
            resolve_desired_outputs(&connected, &rules(source), PanelPolicy::Unchanged)
                .unwrap_or_default()
                .desired[0]
                .scale
                .as_f64()
        };

        assert_eq!(scale_for(b""), 1.25);
        assert_eq!(
            scale_for(br#"sweets.monitor("DP-1", { position = { 0, 0 } })"#),
            1.25
        );
        assert_eq!(scale_for(br#"sweets.monitor("DP-1", { scale = 1 })"#), 1.0);
    }

    #[test]
    fn logical_size_handles_fractional_scale_and_every_transform_family() {
        let configured = rules(
            br#"
                sweets.monitor("normal", { scale = 1.5, transform = "normal" })
                sweets.monitor("90", { scale = 1.5, transform = "90" })
                sweets.monitor("180", { scale = 1.5, transform = "180" })
                sweets.monitor("270", { scale = 1.5, transform = "270" })
                sweets.monitor("flipped", { scale = 1.5, transform = "flipped" })
                sweets.monitor("flipped-90", { scale = 1.5, transform = "flipped-90" })
                sweets.monitor("flipped-180", { scale = 1.5, transform = "flipped-180" })
                sweets.monitor("flipped-270", { scale = 1.5, transform = "flipped-270" })
            "#,
        );
        let scale = configured[0]
            .scale()
            .and_then(sweets_config::MonitorScaleRequest::fixed)
            .unwrap_or_default();
        for rule in configured {
            let expected = if rule.transform().is_some_and(|value| value.swaps_axes()) {
                (1440, 2560)
            } else {
                (2560, 1440)
            };
            assert_eq!(
                logical_output_size((3840, 2160), scale, rule.transform().unwrap_or_default()),
                Some(expected),
                "{}",
                rule.connector().unwrap_or_default()
            );
        }
    }

    #[test]
    fn mixed_scale_placement_uses_transformed_logical_rectangles() {
        let connected = vec![
            ConnectedOutput {
                internal: false,
                physical_size_mm: (0, 0),
                identity: OutputIdentity::default(),
                name: "DP-1".to_owned(),
                modes: modes(),
                adaptive_sync_supported: false,
                rgb_range_supported: false,
                hdr_supported: false,
            },
            ConnectedOutput {
                internal: false,
                physical_size_mm: (0, 0),
                identity: OutputIdentity::default(),
                name: "DP-2".to_owned(),
                modes: modes(),
                adaptive_sync_supported: false,
                rgb_range_supported: false,
                hdr_supported: false,
            },
        ];
        for (scale, expected_x) in [(1.0, 1920), (1.5, 1280)] {
            let source = format!(
                r#"
                    sweets.monitor("DP-1", {{ position = {{ 0, 90 }}, scale = {scale} }})
                    sweets.monitor("DP-2", {{ position = {{ right_of = "DP-1" }}, scale = 1.5, transform = "90" }})
                "#,
            );
            let configured = rules(source.as_bytes());
            let desired = resolve_desired_outputs(&connected, &configured, PanelPolicy::Unchanged)
                .expect("desired output sizes")
                .desired;
            let placements = resolve_output_placements(
                desired
                    .iter()
                    .map(|output| {
                        OutputPlacementInput::new(output.name.clone(), output.logical_size())
                    })
                    .collect(),
                &configured,
                connected.iter().map(ConnectedOutput::monitor_identity),
            )
            .expect("relative placement from scaled geometry");
            assert_eq!(placements[0].location(), (0, 90));
            assert_eq!(placements[1].location(), (expected_x, 90));
        }

        let overlapping = rules(
            br#"
                sweets.monitor("DP-1", { position = { 0, 0 } })
                sweets.monitor("DP-2", {
                    position = { 1900, 0 },
                    scale = 1.5,
                    transform = "90",
                })
            "#,
        );
        let desired = resolve_desired_outputs(&connected, &overlapping, PanelPolicy::Unchanged)
            .unwrap_or_default()
            .desired;
        assert!(matches!(
            resolve_output_placements(
                desired
                    .iter()
                    .map(|output| {
                        OutputPlacementInput::new(output.name.clone(), output.logical_size())
                    })
                    .collect(),
                &overlapping,
                connected.iter().map(ConnectedOutput::monitor_identity),
            ),
            Err(OutputPlacementError::Overlap { .. })
        ));
    }
}
