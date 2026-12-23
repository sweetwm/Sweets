use smithay::input::keyboard::{Error as KeyboardError, XkbConfig};
use sweets_config::{ConfigError, ConfigLoad, KeyboardConfig};
use xkbcommon::xkb;

pub(crate) fn validate(load: &ConfigLoad) -> Result<(), ConfigError> {
    compile(load.config().keyboard())
        .map(|_| ())
        .map_err(|error| {
            ConfigError::invalid_resource(
                load.path().to_path_buf(),
                format_args!("keyboard: {error}"),
            )
        })
}

pub(crate) fn compile(config: &KeyboardConfig) -> Result<xkb::Keymap, KeyboardError> {
    let names = names(config);
    xkb::Keymap::new_from_names(
        &xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
        names.rules,
        names.model,
        names.layout,
        names.variant,
        names.options,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .ok_or(KeyboardError::BadKeymap)
}

pub(crate) fn names(config: &KeyboardConfig) -> XkbConfig<'_> {
    XkbConfig {
        rules: config.rules(),
        model: config.model(),
        layout: config.layout(),
        variant: config.variant(),
        options: (!config.options().is_empty()).then(|| config.options().to_owned()),
    }
}
