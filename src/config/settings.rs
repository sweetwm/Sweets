use sweets_config::{ConfigLayer, Edges, SettingMetadata};
use sweets_ipc::{
    ConfigEdges, ConfigGapSettings, ConfigSetting, ConfigSettingSource, ConfigSettingsSnapshot,
};

use super::ActiveConfig;

impl ActiveConfig {
    pub(crate) fn ipc_settings(&self) -> Option<ConfigSettingsSnapshot> {
        let accepted_generation = self.accepted_generation?;
        let gaps = self.current.gaps();
        let settings = &self.settings;
        Some(ConfigSettingsSnapshot {
            accepted_generation,
            managed_revision: settings.managed_revision.clone(),
            gaps: ConfigGapSettings {
                inner: setting(gaps.inner(), settings.gaps_inner, std::convert::identity),
                outer: setting(gaps.outer(), settings.gaps_outer, edges),
                smart: setting(gaps.smart(), settings.gaps_smart, std::convert::identity),
            },
        })
    }
}

fn setting<T, U>(
    value: T,
    metadata: SettingMetadata<T>,
    convert: impl Fn(T) -> U,
) -> ConfigSetting<U> {
    ConfigSetting {
        value: convert(value),
        source: match metadata.source {
            ConfigLayer::Builtin => ConfigSettingSource::Builtin,
            ConfigLayer::Installed => ConfigSettingSource::Installed,
            ConfigLayer::Managed => ConfigSettingSource::Managed,
            ConfigLayer::User => ConfigSettingSource::User,
        },
        managed_value: metadata.managed_value.map(convert),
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
