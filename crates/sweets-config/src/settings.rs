use crate::{
    BorderPaint, BorderState, Edges, GradientSpace, GradientSpan, border::lua::PAINT_FIELDS,
};

pub(crate) fn paint_field(default: Option<BorderPaint>) -> serde_json::Value {
    use serde_json::json;
    let default = default.map(|paint| match paint.stops() {
        [color] => json!(color.to_hex()),
        stops => json!({
            "stops": stops.iter().map(|color| color.to_hex()).collect::<Vec<_>>(),
            "angle": paint.angle(),
            "space": paint.space().as_str(),
            "span": paint.span().as_str(),
        }),
    });
    json!({
        "type": "paint",
        "max_stops": BorderPaint::MAX_STOPS,
        "max_angle": BorderPaint::MAX_ANGLE,
        "spaces": GradientSpace::ALL.map(GradientSpace::as_str),
        "spans": GradientSpan::ALL.map(GradientSpan::as_str),
        "default": default,
    })
}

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
    pub shadow: ShadowSettingsMetadata,
}

/// source and managed override for each editable shadow field
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ShadowSettingsMetadata {
    pub enabled: SettingMetadata<bool>,
    pub range: SettingMetadata<u16>,
    pub floating_only: SettingMetadata<bool>,
    pub color: SettingMetadata<BorderPaint>,
    pub color_inactive: SettingMetadata<BorderPaint>,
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
