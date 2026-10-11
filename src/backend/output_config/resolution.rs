//! what a connected output is and which monitor rule applies to it

use tracing::{info, warn};

use super::{AdvertisedMode, DesiredOutputState};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct OutputIdentity {
    pub(crate) make: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) serial: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ConnectedOutput {
    pub(crate) name: String,
    pub(crate) identity: OutputIdentity,
    pub(crate) internal: bool,
    pub(crate) physical_size_mm: (i32, i32),
    pub(crate) modes: Vec<AdvertisedMode>,
    pub(crate) adaptive_sync_supported: bool,
    pub(crate) rgb_range_supported: bool,
    /// advertised HDR10 signalling prerequisites, not proof the panel shows HDR well
    pub(crate) hdr_supported: bool,
}

impl ConnectedOutput {
    pub(crate) fn monitor_identity(&self) -> sweets_config::MonitorIdentity<'_> {
        sweets_config::MonitorIdentity {
            connector: &self.name,
            make: self.identity.make.as_deref(),
            model: self.identity.model.as_deref(),
            serial: self.identity.serial.as_deref(),
        }
    }
}

/// the rules that actually apply and the state they produce
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ResolvedOutputs {
    pub(crate) desired: Vec<DesiredOutputState>,
    pub(crate) rules: Vec<sweets_config::MonitorRule>,
    pub(crate) panels: super::PanelOutcome,
}

/// rewrites every rule that matched a connected output to name that connector
pub(crate) fn resolve_monitor_rules(
    outputs: &[ConnectedOutput],
    rules: &[sweets_config::MonitorRule],
) -> Vec<sweets_config::MonitorRule> {
    outputs
        .iter()
        .filter_map(|output| {
            let rule = sweets_config::applicable_monitor_rule(rules, &output.monitor_identity())?;
            Some(rule.resolved_to(&output.name))
        })
        .collect()
}

/// the connector whose rule asks to hold the initial selection
pub(crate) fn startup_focus_output(
    outputs: &[ConnectedOutput],
    rules: &[sweets_config::MonitorRule],
) -> Option<String> {
    resolve_monitor_rules(outputs, rules)
        .into_iter()
        .find(sweets_config::MonitorRule::focus_at_startup)
        .and_then(|rule| rule.connector().map(str::to_owned))
}

/// says which rule each output resolved to and which rules matched nothing
pub(crate) fn log_monitor_resolution(
    outputs: &[ConnectedOutput],
    rules: &[sweets_config::MonitorRule],
) {
    for output in outputs {
        let identity = output.monitor_identity();
        match sweets_config::applicable_monitor_rule(rules, &identity) {
            Some(rule) if matches!(rule.selector(), sweets_config::MonitorSelector::Fallback) => {
                info!(output = output.name, "fallback monitor rule resolved");
            }
            Some(rule) => info!(
                output = output.name,
                make = identity.make,
                model = identity.model,
                matched = describe_selector(rule.selector()),
                "monitor rule resolved"
            ),
            None => info!(
                output = output.name,
                make = identity.make,
                model = identity.model,
                "no monitor rule applies; using backend defaults"
            ),
        }
    }
    for rule in rules {
        // an unused fallback is expected on a fully configured desk
        if matches!(rule.selector(), sweets_config::MonitorSelector::Fallback) {
            continue;
        }
        if outputs
            .iter()
            .any(|output| rule.selector().matches(&output.monitor_identity()))
        {
            continue;
        }
        warn!(
            rule = describe_selector(rule.selector()),
            "monitor rule matches no connected output"
        );
    }
}

fn describe_selector(selector: &sweets_config::MonitorSelector) -> String {
    match selector {
        sweets_config::MonitorSelector::Connector(name) => format!("connector {name}"),
        sweets_config::MonitorSelector::Fallback => "fallback".to_owned(),
        sweets_config::MonitorSelector::Description(description) => {
            let field =
                |label: &str, value: Option<&str>| value.map(|value| format!("{label}={value}"));
            [
                field("make", description.make()),
                field("model", description.model()),
                field("serial", description.serial()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ")
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::AdvertisedMode;
    use super::{ConnectedOutput, OutputIdentity, resolve_monitor_rules, startup_focus_output};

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

    fn panel(name: &str, make: &str, model: &str, serial: &str) -> ConnectedOutput {
        ConnectedOutput {
            internal: false,
            name: name.to_owned(),
            physical_size_mm: (0, 0),
            identity: OutputIdentity {
                make: Some(make.to_owned()),
                model: Some(model.to_owned()),
                serial: Some(serial.to_owned()),
            },
            modes: modes(),
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        }
    }

    /// the development rig: two identical LG panels plus a Dell
    fn rig() -> Vec<ConnectedOutput> {
        vec![
            panel("DP-1", "GSM", "LG ULTRAFINE", "AAA0"),
            panel("DP-2", "DEL", "S2719DGF", "BBB0"),
            panel("DP-4", "GSM", "LG ULTRAFINE", "CCC0"),
        ]
    }

    fn resolved_scales(outputs: &[ConnectedOutput], source: &[u8]) -> Vec<(String, Option<f64>)> {
        resolve_monitor_rules(outputs, &rules(source))
            .iter()
            .map(|rule| {
                (
                    rule.connector().unwrap_or_default().to_owned(),
                    rule.scale()
                        .and_then(sweets_config::MonitorScaleRequest::fixed)
                        .map(sweets_config::MonitorScale::as_f64),
                )
            })
            .collect()
    }

    #[test]
    fn a_description_rule_applies_to_every_panel_it_names() {
        // one rule, two identical panels, and the Dell left alone
        assert_eq!(
            resolved_scales(
                &rig(),
                br#"sweets.monitor({ make = "GSM", model = "LG ULTRAFINE" }, { scale = 1.5 })"#,
            ),
            vec![
                ("DP-1".to_owned(), Some(1.5)),
                ("DP-4".to_owned(), Some(1.5)),
            ]
        );

        // a serial separates them again
        assert_eq!(
            resolved_scales(
                &rig(),
                br#"sweets.monitor({ serial = "CCC0" }, { scale = 2.0 })"#,
            ),
            vec![("DP-4".to_owned(), Some(2.0))]
        );
    }

    #[test]
    fn connector_rules_win_and_declaration_order_breaks_a_tie() {
        // the connector rule beats the description rule covering the same panel,
        // whichever order they are written in
        for source in [
            br#"
                sweets.monitor("DP-1", { scale = 2.0 })
                sweets.monitor({ make = "GSM" }, { scale = 1.5 })
            "#
            .as_slice(),
            br#"
                sweets.monitor({ make = "GSM" }, { scale = 1.5 })
                sweets.monitor("DP-1", { scale = 2.0 })
            "#
            .as_slice(),
        ] {
            assert_eq!(
                resolved_scales(&rig(), source),
                vec![
                    ("DP-1".to_owned(), Some(2.0)),
                    ("DP-4".to_owned(), Some(1.5)),
                ]
            );
        }

        // between two description rules the first declared wins
        assert_eq!(
            resolved_scales(
                &rig(),
                br#"
                    sweets.monitor({ make = "GSM" }, { scale = 1.5 })
                    sweets.monitor({ model = "LG ULTRAFINE" }, { scale = 2.0 })
                "#,
            ),
            vec![
                ("DP-1".to_owned(), Some(1.5)),
                ("DP-4".to_owned(), Some(1.5)),
            ]
        );
    }

    #[test]
    fn fallback_is_third_tier_and_resolves_independently() {
        for source in [
            br#"
                sweets.monitor("*", { scale = 1.25, adaptive_sync = true, rgb_range = "full" })
                sweets.monitor({ make = "GSM" }, { scale = 1.5 })
                sweets.monitor("DP-1", { scale = 2.0 })
            "#
            .as_slice(),
            br#"
                sweets.monitor("DP-1", { scale = 2.0 })
                sweets.monitor({ make = "GSM" }, { scale = 1.5 })
                sweets.monitor("*", { scale = 1.25, adaptive_sync = true, rgb_range = "full" })
            "#
            .as_slice(),
        ] {
            assert_eq!(
                resolved_scales(&rig(), source),
                vec![
                    ("DP-1".to_owned(), Some(2.0)),
                    ("DP-2".to_owned(), Some(1.25)),
                    ("DP-4".to_owned(), Some(1.5)),
                ]
            );
        }

        let outputs = rig();
        let configured = rules(br#"sweets.monitor("*", { scale = 1.25 })"#);
        let once = resolve_monitor_rules(&outputs, &configured);
        assert_eq!(once.len(), 3);
        assert_eq!(resolve_monitor_rules(&outputs, &once), once);
    }

    #[test]
    fn a_rule_naming_nothing_connected_resolves_to_nothing() {
        // an unmatched rule is not an error, and must not attach to a panel that
        // merely shares one field
        assert!(
            resolved_scales(
                &rig(),
                br#"sweets.monitor({ make = "GSM", model = "NOT PRESENT" }, { scale = 1.5 })"#,
            )
            .is_empty()
        );
        assert!(resolved_scales(&rig(), br#"sweets.monitor("DP-9", { scale = 1.5 })"#).is_empty());

        // an output with no EDID can only be named by its connector
        let headless = vec![ConnectedOutput {
            internal: false,
            name: "HL-1".to_owned(),
            physical_size_mm: (0, 0),
            identity: OutputIdentity::default(),
            modes: modes(),
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        }];
        assert!(
            resolved_scales(
                &headless,
                br#"sweets.monitor({ make = "GSM" }, { scale = 1.5 })"#
            )
            .is_empty()
        );
    }

    #[test]
    fn startup_focus_resolves_through_a_description_rule() {
        let outputs = rig();
        // the whole point of resolving first: a description rule names no
        // connector until it has been matched
        assert_eq!(
            startup_focus_output(
                &outputs,
                &rules(br#"sweets.monitor({ serial = "CCC0" }, { focus_at_startup = true })"#),
            ),
            Some("DP-4".to_owned())
        );
        assert_eq!(
            startup_focus_output(
                &outputs,
                &rules(br#"sweets.monitor("DP-2", { focus_at_startup = true })"#),
            ),
            Some("DP-2".to_owned())
        );

        // a rule that sets it false, or names nothing connected, asks for nothing
        assert_eq!(
            startup_focus_output(
                &outputs,
                &rules(br#"sweets.monitor("DP-2", { focus_at_startup = false, scale = 2.0 })"#),
            ),
            None
        );
        assert_eq!(
            startup_focus_output(
                &outputs,
                &rules(br#"sweets.monitor("DP-9", { focus_at_startup = true })"#),
            ),
            None
        );
        assert_eq!(startup_focus_output(&outputs, &[]), None);
    }

    #[test]
    fn resolution_is_idempotent() {
        // apply_effective_monitor_rules resolves what the recovery loop already
        // resolved, so a second pass must be a no-op
        let outputs = rig();
        let configured = rules(br#"sweets.monitor({ make = "GSM" }, { scale = 1.5 })"#);
        let once = resolve_monitor_rules(&outputs, &configured);
        assert_eq!(resolve_monitor_rules(&outputs, &once), once);
    }
}
