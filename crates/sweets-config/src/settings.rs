use crate::{BorderPaint, BorderState, Edges, border::lua::PAINT_FIELDS};

/// layer that last assigned a setting during evaluation
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ConfigLayer {
    #[default]
    Builtin,
    Installed,
    Managed,
    User,
}

/// source and optional managed override for one setting
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SettingMetadata<T> {
    pub source: ConfigLayer,
    pub managed_value: Option<T>,
}

impl<T> SettingMetadata<T> {
    pub(crate) fn assign(&mut self, layer: ConfigLayer, value: T) {
        self.source = layer;
        if layer == ConfigLayer::Managed {
            self.managed_value = Some(value);
        }
    }
}

/// managed settings metadata from the same evaluation as the typed config
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SettingsMetadata {
    /// lowercase SHA-256 of the evaluated managed file, if present
    pub managed_revision: Option<String>,
    pub gaps_inner: SettingMetadata<u16>,
    pub gaps_outer: SettingMetadata<Edges>,
    pub gaps_smart: SettingMetadata<bool>,
    pub border: BorderSettingsMetadata,
}

/// source and managed override for each configurable border field
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BorderSettingsMetadata {
    pub width: SettingMetadata<u16>,
    pub smart: SettingMetadata<bool>,
    paints: [SettingMetadata<BorderPaint>; PAINT_FIELDS.len()],
}

impl BorderSettingsMetadata {
    pub fn paint(&self, state: BorderState) -> SettingMetadata<BorderPaint> {
        self.paints[state as usize]
    }

    pub(crate) fn assign_paint(
        &mut self,
        state: BorderState,
        layer: ConfigLayer,
        paint: BorderPaint,
    ) {
        self.paints[state as usize].assign(layer, paint);
    }
}
