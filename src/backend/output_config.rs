use std::{error::Error, fmt};

const REFRESH_TOLERANCE_MILLIHERTZ: i32 = 500;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AdvertisedMode {
    pub(crate) size: (i32, i32),
    pub(crate) refresh_millihertz: i32,
    pub(crate) preferred: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ConnectedOutput {
    pub(crate) name: String,
    pub(crate) modes: Vec<AdvertisedMode>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DesiredOutputState {
    pub(crate) name: String,
    pub(crate) enabled: bool,
    pub(crate) mode: AdvertisedMode,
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
    AllConnectedDisabled,
}

impl fmt::Display for OutputConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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
) -> Result<Vec<DesiredOutputState>, OutputConfigError> {
    let mut desired = outputs
        .iter()
        .map(|output| resolve_output(output, rule_for(rules, &output.name)))
        .collect::<Result<Vec<_>, _>>()?;
    desired.sort_by(|first, second| first.name.cmp(&second.name));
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
    Ok(desired)
}

fn resolve_output(
    output: &ConnectedOutput,
    rule: Option<&sweets_config::MonitorRule>,
) -> Result<DesiredOutputState, OutputConfigError> {
    if output.modes.is_empty() {
        return Err(OutputConfigError::NoModes(output.name.clone()));
    }
    let configured_mode = rule.and_then(|rule| rule.mode());
    let configured_refresh = rule.and_then(|rule| rule.refresh());
    let candidates = output
        .modes
        .iter()
        .copied()
        .filter(|mode| {
            configured_mode.is_none_or(|configured| {
                mode.size
                    == (
                        i32::from(configured.width()),
                        i32::from(configured.height()),
                    )
            })
        })
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        let Some(configured) = configured_mode else {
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
                size: configured_mode
                    .map(|mode| (mode.width(), mode.height()))
                    .unwrap_or_default(),
                refresh_millihertz: refresh.millihertz(),
            })?
    } else {
        candidates
            .into_iter()
            .max_by_key(|mode| {
                (
                    mode.preferred,
                    i64::from(mode.size.0) * i64::from(mode.size.1),
                    mode.refresh_millihertz,
                )
            })
            .ok_or_else(|| OutputConfigError::NoModes(output.name.clone()))?
    };
    Ok(DesiredOutputState {
        name: output.name.clone(),
        enabled: rule.and_then(|rule| rule.enabled()).unwrap_or(true),
        mode,
    })
}

fn rule_for<'a>(
    rules: &'a [sweets_config::MonitorRule],
    name: &str,
) -> Option<&'a sweets_config::MonitorRule> {
    rules.iter().find(|rule| rule.name() == name)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{AdvertisedMode, ConnectedOutput, OutputConfigError, resolve_desired_outputs};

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

    #[test]
    fn resolution_refresh_enablement_and_no_op_state_resolve_deterministically() {
        let connected = vec![
            ConnectedOutput {
                name: "DP-1".to_owned(),
                modes: modes(),
            },
            ConnectedOutput {
                name: "DP-2".to_owned(),
                modes: modes(),
            },
        ];
        let configured = rules(
            br#"
                sweets.monitor("DP-1", {
                    mode = { 1920, 1080 },
                    refresh_hz = 144,
                })
                sweets.monitor("DP-2", { enabled = false })
            "#,
        );
        let first = resolve_desired_outputs(&connected, &configured).unwrap_or_default();
        let second = resolve_desired_outputs(&connected, &configured).unwrap_or_default();
        assert_eq!(first, second);
        assert_eq!(first[0].mode.refresh_millihertz, 143_997);
        assert!(!first[1].enabled);
    }

    #[test]
    fn unsupported_and_last_disabled_candidates_fail_as_a_unit() {
        let connected = vec![ConnectedOutput {
            name: "DP-1".to_owned(),
            modes: modes(),
        }];
        let unsupported = rules(br#"sweets.monitor("DP-1", { mode = { 3840, 2160 } })"#);
        assert!(matches!(
            resolve_desired_outputs(&connected, &unsupported),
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
            resolve_desired_outputs(&connected, &unsupported_refresh),
            Err(OutputConfigError::UnsupportedRefresh { .. })
        ));

        let disabled = rules(br#"sweets.monitor("DP-1", { enabled = false })"#);
        assert_eq!(
            resolve_desired_outputs(&connected, &disabled),
            Err(OutputConfigError::AllConnectedDisabled)
        );
    }

    #[test]
    fn removing_explicit_fields_restores_backend_defaults() {
        let connected = vec![ConnectedOutput {
            name: "DP-1".to_owned(),
            modes: modes(),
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
        let configured = resolve_desired_outputs(&connected, &explicit).unwrap_or_default();
        assert_eq!(configured[0].mode.refresh_millihertz, 143_997);

        let defaults = resolve_desired_outputs(&connected, &[]).unwrap_or_default();
        assert_eq!(defaults[0].mode.refresh_millihertz, 59_940);
        assert!(defaults[0].enabled);
    }
}
