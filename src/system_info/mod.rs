mod os;
mod print;

use sweets_ipc::{BuildInfo, SystemInfoSnapshot};

pub(crate) use print::write;

pub(crate) fn local() -> SystemInfoSnapshot {
    SystemInfoSnapshot {
        build: build(),
        os: os::collect(),
        runtime: None,
    }
}

pub(crate) fn build() -> BuildInfo {
    BuildInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        revision: known(env!("SWEETS_META_REVISION")),
        modified: match env!("SWEETS_META_MODIFIED") {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        profile: text(env!("SWEETS_META_PROFILE")),
        target: text(env!("SWEETS_META_TARGET")),
        rustc: text(env!("SWEETS_META_RUSTC")),
        protocol_version: sweets_ipc::PROTOCOL_VERSION,
        smithay_revision: text(env!("SWEETS_META_SMITHAY_REVISION")),
        smithay_features: env!("SWEETS_META_SMITHAY_FEATURES")
            .split(',')
            .filter(|feature| !feature.is_empty())
            .take(sweets_ipc::MAX_SYSTEM_INFO_FEATURES)
            .map(text)
            .collect(),
        smithay_features_truncated: env!("SWEETS_META_SMITHAY_FEATURES")
            .split(',')
            .filter(|feature| !feature.is_empty())
            .count()
            > sweets_ipc::MAX_SYSTEM_INFO_FEATURES,
    }
}

fn known(value: &str) -> Option<String> {
    (value != "unknown" && !value.is_empty()).then(|| text(value))
}

/// keep driver/OS data bounded and prevent terminal control sequences in reports
pub(crate) fn text(value: &str) -> String {
    let mut text = String::new();
    for character in value.chars() {
        let character = if character.is_control() {
            ' '
        } else {
            character
        };
        if text.len() + character.len_utf8() > sweets_ipc::MAX_SYSTEM_INFO_STRING_BYTES {
            break;
        }
        text.push(character);
    }
    text.trim().to_owned()
}
