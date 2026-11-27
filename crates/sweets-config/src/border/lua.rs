use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    BorderConfig, BorderOverride, BorderPaint, BorderState, BorderWidthOverride, GradientSpace,
    GradientSpan, Rgba,
    lua::{
        Candidate, SettingFields, boolean_value, for_each_field, integer_value, parse_color,
        schema_error, string_value,
    },
    settings::paint_field,
};

pub(crate) const TABLE: &str = "border";
const WIDTH: &str = "width";
const SMART: &str = "smart";
pub(crate) const PAINT_FIELDS: [(&str, BorderState); 7] = [
    ("focused", BorderState::Focused),
    ("unfocused", BorderState::Unfocused),
    ("urgent", BorderState::Urgent),
    ("unresponsive", BorderState::Unresponsive),
    ("pinned", BorderState::Pinned),
    ("above", BorderState::Above),
    ("captured", BorderState::Captured),
];

pub(crate) fn schema() -> serde_json::Value {
    use serde_json::{Map, json};
    let defaults = BorderConfig::default();
    let mut fields = Map::from_iter([
        (
            WIDTH.to_owned(),
            json!({"type": "integer", "min": 0, "max": BorderConfig::MAX_WIDTH, "default": defaults.width()}),
        ),
        (
            SMART.to_owned(),
            json!({"type": "boolean", "default": defaults.smart()}),
        ),
    ]);
    fields.extend(
        PAINT_FIELDS
            .into_iter()
            .map(|(name, state)| (name.to_owned(), paint_field(defaults.paint_for(state)))),
    );
    json!({"fields": fields})
}

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
    fields: SettingFields,
) -> mlua::Result<()> {
    sweets.set(
        TABLE,
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.border_seen {
                return Err(schema_error("sweets.border may be declared only once"));
            }
            candidate.border_seen = true;
            parse(table, &mut candidate, fields)
        })?,
    )
}

fn parse(table: Table, candidate: &mut Candidate, fields: SettingFields) -> mlua::Result<()> {
    let layer = candidate.layer;
    let border = candidate.config.border_mut();
    let settings = &mut candidate.settings.border;
    for_each_field(table, TABLE, |key, value| {
        let key = key.as_str();
        let state = PAINT_FIELDS
            .iter()
            .find_map(|(name, state)| (*name == key).then_some(*state));
        if matches!(fields, SettingFields::Managed)
            && !matches!(key, WIDTH | SMART)
            && state.is_none()
        {
            return Err(schema_error(format!(
                "border field `{key}` is unavailable in managed settings"
            )));
        }
        match key {
            WIDTH => {
                let width =
                    integer_value(value, "border.width", 0, i32::from(BorderConfig::MAX_WIDTH))?
                        as u16;
                border.set_width(width);
                settings.width.assign(layer, width);
            }
            SMART => {
                let smart = boolean_value(value, "border.smart")?;
                border.set_smart(smart);
                settings.smart.assign(layer, smart);
            }
            _ => {
                let Some(state) = state else {
                    return Err(schema_error(format!("unknown border field `{key}`")));
                };
                let paint = parse_paint(value, &format!("border.{key}"))?;
                border.set_paint(state, paint);
                settings.assign_paint(state, layer, paint);
            }
        }
        Ok(())
    })
}

/// parses a rule's border, which is either a boolean or a table naming any
/// of width and the global border states
pub(crate) fn parse_override(value: Value, field: &str) -> mlua::Result<BorderOverride> {
    if let Value::Boolean(enabled) = value {
        return Ok(BorderOverride {
            width: Some(if enabled {
                BorderWidthOverride::Inherit
            } else {
                BorderWidthOverride::Fixed(0)
            }),
            ..Default::default()
        });
    }
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{field} must be false, true, or a table naming width, focused, \
             unfocused, urgent, unresponsive, pinned, above, or captured"
        )));
    };
    let mut resolved = BorderOverride::default();
    for_each_field(table, field, |key, value| match key.as_str() {
        "width" => {
            let width = integer_value(
                value,
                &format!("{field}.width"),
                0,
                i32::from(BorderConfig::MAX_WIDTH),
            )?;
            resolved.width = Some(BorderWidthOverride::Fixed(width as u16));
            Ok(())
        }
        "focused" => {
            resolved.focused = Some(parse_paint(value, &format!("{field}.focused"))?);
            Ok(())
        }
        "unfocused" => {
            resolved.unfocused = Some(parse_paint(value, &format!("{field}.unfocused"))?);
            Ok(())
        }
        "urgent" => {
            resolved.urgent = Some(parse_paint(value, &format!("{field}.urgent"))?);
            Ok(())
        }
        "unresponsive" => {
            resolved.unresponsive = Some(parse_paint(value, &format!("{field}.unresponsive"))?);
            Ok(())
        }
        "pinned" => {
            resolved.pinned = Some(parse_paint(value, &format!("{field}.pinned"))?);
            Ok(())
        }
        "above" => {
            resolved.above = Some(parse_paint(value, &format!("{field}.above"))?);
            Ok(())
        }
        "captured" => {
            resolved.captured = Some(parse_paint(value, &format!("{field}.captured"))?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown {field} field `{key}`"))),
    })?;
    if resolved.is_empty() {
        return Err(schema_error(format!(
            "{field} requires a width, focused, unfocused, urgent, unresponsive, pinned, above, or captured field"
        )));
    }
    Ok(resolved)
}

/// parses a solid color or a gradient
pub(crate) fn parse_paint(value: Value, field: &str) -> mlua::Result<BorderPaint> {
    let Value::Table(table) = value else {
        return Ok(BorderPaint::solid(parse_stop(value, field)?));
    };
    let mut stops: Vec<Option<Rgba>> = Vec::new();
    let mut angle = None;
    let mut space = GradientSpace::default();
    let mut span = GradientSpan::default();
    let mut seen = 0usize;
    table.for_each::<Value, Value>(|key, value| {
        seen += 1;
        if seen > BorderPaint::MAX_STOPS + 3 {
            return Err(stop_count_error(field));
        }
        match key {
            Value::Integer(index) => {
                let index = usize::try_from(index)
                    .ok()
                    .filter(|index| (1..=BorderPaint::MAX_STOPS).contains(index))
                    .ok_or_else(|| stop_count_error(field))?;
                if stops.len() < index {
                    stops.resize(index, None);
                }
                stops[index - 1] = Some(parse_stop(value, &format!("{field}[{index}]"))?);
                Ok(())
            }
            Value::String(key) if key.as_bytes().as_ref() == b"angle" => {
                angle = Some(integer_value(
                    value,
                    &format!("{field}.angle"),
                    0,
                    i32::from(BorderPaint::MAX_ANGLE),
                )? as u16);
                Ok(())
            }
            Value::String(key) if key.as_bytes().as_ref() == b"space" => {
                let name = string_value(value, &format!("{field}.space"))?;
                space = GradientSpace::ALL
                    .into_iter()
                    .find(|space| space.as_str() == name)
                    .ok_or_else(|| {
                        schema_error(format!("{field}.space must be srgb, linear, or oklab"))
                    })?;
                Ok(())
            }
            Value::String(key) if key.as_bytes().as_ref() == b"span" => {
                let name = string_value(value, &format!("{field}.span"))?;
                span = GradientSpan::ALL
                    .into_iter()
                    .find(|span| span.as_str() == name)
                    .ok_or_else(|| {
                        schema_error(format!("{field}.span must be window or monitor"))
                    })?;
                Ok(())
            }
            _ => Err(schema_error(format!(
                "{field} takes gradient stops, angle, space, and span"
            ))),
        }
    })?;
    let stops = stops
        .into_iter()
        .collect::<Option<Vec<Rgba>>>()
        .filter(|stops| !stops.is_empty())
        .ok_or_else(|| {
            schema_error(format!(
                "{field} gradient stops must be a dense list of colors"
            ))
        })?;
    BorderPaint::gradient(&stops, angle.unwrap_or(0), space, span)
        .ok_or_else(|| stop_count_error(field))
}

fn stop_count_error(field: &str) -> mlua::Error {
    schema_error(format!(
        "{field} takes 1 to {} gradient stops with optional angle, space, and span",
        BorderPaint::MAX_STOPS
    ))
}

fn parse_stop(value: Value, field: &str) -> mlua::Result<Rgba> {
    let text = string_value(value, field)?;
    parse_color(&text).ok_or_else(|| schema_error(format!("{field} must be #RRGGBB or #RRGGBBAA")))
}

#[cfg(test)]
mod tests {
    use crate::{GradientSpace, GradientSpan};

    #[test]
    fn a_full_gradient_accepts_all_fields_and_rejects_unknown_space_or_span() {
        let source = r##"sweets.border({ focused = {
            "#111111", "#222222", "#333333", "#444444",
            "#555555", "#666666", "#777777", "#888888",
            angle = 359, space = "oklab", span = "monitor",
        } })"##;
        let config = crate::load_source("border.lua", source.as_bytes())
            .expect("eight stops may use both named fields");
        assert_eq!(config.border().focused().space(), GradientSpace::Oklab);
        assert_eq!(config.border().focused().span(), GradientSpan::Monitor);

        for invalid in [r#""hsl""#, "true", "1"] {
            let source = source.replace(r#""oklab""#, invalid);
            let error = crate::load_source("border.lua", source.as_bytes())
                .expect_err("invalid gradient space");
            assert!(
                error.to_string().contains("border.focused.space"),
                "{error}"
            );
        }
        for invalid in [r#""output""#, "true", "1"] {
            let source = source.replace(r#""monitor""#, invalid);
            let error = crate::load_source("border.lua", source.as_bytes())
                .expect_err("invalid gradient span");
            assert!(error.to_string().contains("border.focused.span"), "{error}");
        }
    }
}
