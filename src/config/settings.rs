use sweets_config::{BorderPaint, BorderState, ConfigLayer, Edges, SettingMetadata};
use sweets_ipc::{
    ConfigBorderSettings, ConfigEdges, ConfigGapSettings, ConfigPaint, ConfigSetting,
    ConfigSettingSource, ConfigSettingsSnapshot, ConfigShadowSettings,
};

use super::ActiveConfig;

impl ActiveConfig {
    pub(crate) fn ipc_settings(&self) -> Option<Box<ConfigSettingsSnapshot>> {
        let accepted_generation = self.accepted_generation?;
        let gaps = self.current.gaps();
        let border = self.current.border();
        let shadow = self.current.shadow();
        let settings = &self.settings;
        let required = |state, value| setting(value, settings.border.paint(state), paint);
        let optional =
            |state| optional_paint(border.paint_for(state), settings.border.paint(state));
        Some(Box::new(ConfigSettingsSnapshot {
            accepted_generation,
            managed_revision: settings.managed_revision.clone(),
            gaps: ConfigGapSettings {
                inner: setting(gaps.inner(), settings.gaps_inner, std::convert::identity),
                outer: setting(gaps.outer(), settings.gaps_outer, edges),
                smart: setting(gaps.smart(), settings.gaps_smart, std::convert::identity),
            },
            border: ConfigBorderSettings {
                width: setting(
                    border.width(),
                    settings.border.width,
                    std::convert::identity,
                ),
                smart: setting(
                    border.smart(),
                    settings.border.smart,
                    std::convert::identity,
                ),
                focused: required(BorderState::Focused, border.focused()),
                unfocused: required(BorderState::Unfocused, border.unfocused()),
                urgent: required(BorderState::Urgent, border.urgent()),
                unresponsive: required(BorderState::Unresponsive, border.unresponsive()),
                pinned: optional(BorderState::Pinned),
                above: optional(BorderState::Above),
                captured: optional(BorderState::Captured),
            },
            shadow: ConfigShadowSettings {
                enabled: setting(
                    shadow.enabled(),
                    settings.shadow.enabled,
                    std::convert::identity,
                ),
                range: setting(
                    shadow.range().value(),
                    settings.shadow.range,
                    std::convert::identity,
                ),
                floating_only: setting(
                    shadow.floating_only(),
                    settings.shadow.floating_only,
                    std::convert::identity,
                ),
                color: setting(shadow.color(), settings.shadow.color, paint),
                color_inactive: optional_paint(
                    shadow.inactive_color_override(),
                    settings.shadow.color_inactive,
                ),
            },
        }))
    }
}

fn optional_paint(
    value: Option<BorderPaint>,
    metadata: SettingMetadata<BorderPaint>,
) -> ConfigSetting<Option<ConfigPaint>, ConfigPaint> {
    ConfigSetting {
        value: value.map(paint),
        source: source(metadata.source),
        managed_value: metadata.managed_value.map(paint),
    }
}

fn setting<T, U>(
    value: T,
    metadata: SettingMetadata<T>,
    convert: impl Fn(T) -> U,
) -> ConfigSetting<U> {
    ConfigSetting {
        value: convert(value),
        source: source(metadata.source),
        managed_value: metadata.managed_value.map(convert),
    }
}

fn source(layer: ConfigLayer) -> ConfigSettingSource {
    match layer {
        ConfigLayer::Builtin => ConfigSettingSource::Builtin,
        ConfigLayer::Installed => ConfigSettingSource::Installed,
        ConfigLayer::Managed => ConfigSettingSource::Managed,
        ConfigLayer::User => ConfigSettingSource::User,
    }
}

fn paint(value: BorderPaint) -> ConfigPaint {
    match value.stops() {
        [color] => ConfigPaint::Solid(color.to_hex()),
        stops => ConfigPaint::Gradient {
            stops: stops.iter().map(|color| color.to_hex()).collect(),
            angle: value.angle(),
            space: ipc_gradient_space(value.space()),
            span: ipc_gradient_span(value.span()),
        },
    }
}

pub(crate) fn ipc_gradient_space(space: sweets_config::GradientSpace) -> sweets_ipc::GradientSpace {
    use sweets_config::GradientSpace;
    match space {
        GradientSpace::Srgb => sweets_ipc::GradientSpace::Srgb,
        GradientSpace::Linear => sweets_ipc::GradientSpace::Linear,
        GradientSpace::Oklab => sweets_ipc::GradientSpace::Oklab,
    }
}

pub(crate) fn ipc_gradient_span(span: sweets_config::GradientSpan) -> sweets_ipc::GradientSpan {
    use sweets_config::GradientSpan;
    match span {
        GradientSpan::Window => sweets_ipc::GradientSpan::Window,
        GradientSpan::Monitor => sweets_ipc::GradientSpan::Monitor,
    }
}

fn edges(value: Edges) -> ConfigEdges {
    ConfigEdges {
        top: value.top(),
        bottom: value.bottom(),
        left: value.left(),
        right: value.right(),
    }
}

#[cfg(test)]
mod tests {
    use super::{ConfigPaint, paint};

    #[test]
    fn border_paint_round_trips_through_the_settings_representation() {
        let parse = |value: &str| {
            let source = format!("sweets.border({{ focused = {value} }})");
            sweets_config::load_source("border.lua", source.as_bytes())
                .expect("paint should parse")
                .border()
                .focused()
        };
        for value in [
            r##""#1209Af8E""##,
            r##"{"#1209Af8E", angle = 72, space = "oklab"}"##,
            r##"{"#1209Af8E", "#ab005FC3", angle = 137}"##,
            r##"{"#1209Af8E", "#ab005FC3", angle = 137, space = "oklab"}"##,
            r##"{"#1209Af8E", "#ab005FC3", angle = 137, space = "linear"}"##,
            r##"{"#1209Af8E", "#ab005FC3", angle = 137, space = "oklab", span = "monitor"}"##,
        ] {
            let original = parse(value);
            let lua = match paint(original) {
                ConfigPaint::Solid(color) => format!("{color:?}"),
                ConfigPaint::Gradient {
                    stops,
                    angle,
                    space,
                    span,
                } => {
                    let stops = stops
                        .iter()
                        .map(|stop| format!("{stop:?}"))
                        .collect::<Vec<_>>();
                    let space = serde_json::to_string(&space).expect("serialize space");
                    let span = serde_json::to_string(&span).expect("serialize span");
                    format!(
                        "{{ {}, angle = {angle}, space = {space}, span = {span} }}",
                        stops.join(", ")
                    )
                }
            };
            assert_eq!(parse(&lua), original, "exported as {lua}");
        }
    }
}
