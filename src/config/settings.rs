use sweets_config::{BorderPaint, BorderState, ConfigLayer, Edges, SettingMetadata};
use sweets_ipc::{
    ConfigBorderSettings, ConfigEdges, ConfigGapSettings, ConfigPaint, ConfigSetting,
    ConfigSettingSource, ConfigSettingsSnapshot,
};

use super::ActiveConfig;

impl ActiveConfig {
    pub(crate) fn ipc_settings(&self) -> Option<Box<ConfigSettingsSnapshot>> {
        let accepted_generation = self.accepted_generation?;
        let gaps = self.current.gaps();
        let border = self.current.border();
        let settings = &self.settings;
        let required = |state, value| setting(value, settings.border.paint(state), paint);
        let optional = |state| {
            let metadata = settings.border.paint(state);
            ConfigSetting {
                value: border.paint_for(state).map(paint),
                source: source(metadata.source),
                managed_value: metadata.managed_value.map(paint),
            }
        };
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
        }))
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
        },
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
            r##"{"#1209Af8E", angle = 72}"##,
            r##"{"#1209Af8E", "#ab005FC3", angle = 137}"##,
        ] {
            let original = parse(value);
            let lua = match paint(original) {
                ConfigPaint::Solid(color) => format!("{color:?}"),
                ConfigPaint::Gradient { stops, angle } => {
                    let stops = stops
                        .iter()
                        .map(|stop| format!("{stop:?}"))
                        .collect::<Vec<_>>();
                    format!("{{ {}, angle = {angle} }}", stops.join(", "))
                }
            };
            assert_eq!(parse(&lua), original, "exported as {lua}");
        }
    }
}
