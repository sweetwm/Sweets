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
