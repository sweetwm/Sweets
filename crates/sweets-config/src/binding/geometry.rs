use mlua::Value;

use crate::{
    RuleLength, RulePosition, WindowAnchor,
    lua::{for_each_field, schema_error},
    rule::lua::{parse_length, parse_position, table_value},
};

/// content dimensions and placement resolved against the current floating work area
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FloatingGeometryPreset {
    width: Option<RuleLength>,
    height: Option<RuleLength>,
    position: Option<RulePosition>,
}

impl FloatingGeometryPreset {
    /// validates content dimensions and optional inward offsets from a work-area anchor
    pub fn anchored(
        width: Option<f64>,
        height: Option<f64>,
        position: Option<(WindowAnchor, f64, f64)>,
    ) -> Option<Self> {
        fn length(value: Option<f64>) -> Option<Option<RuleLength>> {
            value.map_or(Some(None), |value| RuleLength::new(value).map(Some))
        }
        let position = match position {
            Some((anchor, x, y)) => Some(RulePosition::AnchoredOffset(
                anchor,
                RuleLength::offset(x)?,
                RuleLength::offset(y)?,
            )),
            None => None,
        };
        let preset = Self {
            width: length(width)?,
            height: length(height)?,
            position,
        };
        (preset.width.is_some() || preset.height.is_some() || preset.position.is_some())
            .then_some(preset)
    }

    pub fn width(&self) -> Option<RuleLength> {
        self.width
    }

    pub fn height(&self) -> Option<RuleLength> {
        self.height
    }

    pub fn position(&self) -> Option<RulePosition> {
        self.position
    }

    pub(crate) fn parse(value: Value) -> mlua::Result<Self> {
        let context = "set_floating_geometry binding argument";
        let table = table_value(value, context)?;
        let mut preset = Self {
            width: None,
            height: None,
            position: None,
        };
        for_each_field(table, context, |key, value| {
            match key.as_str() {
                "width" => preset.width = Some(parse_length(value, &format!("{context} width"))?),
                "height" => {
                    preset.height = Some(parse_length(value, &format!("{context} height"))?)
                }
                "position" => {
                    preset.position = Some(parse_position(value, &format!("{context} position"))?)
                }
                _ => return Err(schema_error(format!("unknown {context} field `{key}`"))),
            }
            Ok(())
        })?;
        if preset.width.is_none() && preset.height.is_none() && preset.position.is_none() {
            return Err(schema_error(format!(
                "{context} requires width, height, or position"
            )));
        }
        Ok(preset)
    }

    pub(crate) fn describe(&self) -> String {
        let mut fields = Vec::new();
        if let Some(width) = self.width {
            fields.push(format!("width={}", width.value()));
        }
        if let Some(height) = self.height {
            fields.push(format!("height={}", height.value()));
        }
        if let Some(position) = self.position {
            let value = match position {
                RulePosition::Anchor(anchor) => anchor_name(anchor).to_owned(),
                RulePosition::Coordinates(x, y) => format!("{{{}, {}}}", x.value(), y.value()),
                RulePosition::AnchoredOffset(anchor, x, y) => format!(
                    "{{anchor={}, x={}, y={}}}",
                    anchor_name(anchor),
                    x.value(),
                    y.value()
                ),
                RulePosition::Pointer => "pointer".to_owned(),
            };
            fields.push(format!("position={value}"));
        }
        fields.join(", ")
    }
}

fn anchor_name(anchor: WindowAnchor) -> &'static str {
    match anchor {
        WindowAnchor::Center => "center",
        WindowAnchor::TopLeft => "top-left",
        WindowAnchor::Top => "top",
        WindowAnchor::TopRight => "top-right",
        WindowAnchor::Left => "left",
        WindowAnchor::Right => "right",
        WindowAnchor::BottomLeft => "bottom-left",
        WindowAnchor::Bottom => "bottom",
        WindowAnchor::BottomRight => "bottom-right",
    }
}
