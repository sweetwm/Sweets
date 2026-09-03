use mlua::Value;

use crate::{
    BlurMode, PopupAppearancePolicy, ViewOpacity,
    lua::{boolean_value, for_each_field, number_value, schema_error, string_value},
    rule::lua::table_value,
    window::lua::parse_corner_radius,
};

/// Parses `opacity`, which is either one number for both focus states or a
/// table naming them
pub(crate) fn parse_opacity_pair(
    value: Value,
    field: &str,
) -> mlua::Result<(Option<ViewOpacity>, Option<ViewOpacity>)> {
    let Value::Table(table) = value else {
        let opacity = parse_opacity(value, field)?;
        return Ok((Some(opacity), Some(opacity)));
    };
    let mut focused = None;
    let mut unfocused = None;
    for_each_field(table, field, |key, value| match key.as_str() {
        "focused" => {
            focused = Some(parse_opacity(value, &format!("{field}.focused"))?);
            Ok(())
        }
        "unfocused" => {
            unfocused = Some(parse_opacity(value, &format!("{field}.unfocused"))?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown {field} field `{key}`"))),
    })?;
    if focused.is_none() && unfocused.is_none() {
        return Err(schema_error(format!(
            "{field} requires a focused or unfocused field"
        )));
    }
    Ok((focused, unfocused))
}

fn parse_opacity(value: Value, field: &str) -> mlua::Result<ViewOpacity> {
    let value = number_value(value, field)?;
    ViewOpacity::new(value)
        .ok_or_else(|| schema_error(format!("{field} must be finite and between 0.0 and 1.0")))
}

pub(crate) fn parse_popup_policy(
    value: Value,
    context: &str,
) -> mlua::Result<PopupAppearancePolicy> {
    let table = table_value(value, context)?;
    let mut opacity = None;
    let mut blur = None;
    let mut blur_mode = None;
    let mut corner_radius = None;

    for_each_field(table, context, |key, value| match key.as_str() {
        "opacity" => {
            opacity = Some(parse_opacity(value, &format!("{context} opacity"))?);
            Ok(())
        }
        "blur" => {
            blur = Some(boolean_value(value, &format!("{context} blur"))?);
            Ok(())
        }
        "blur_mode" => {
            let value = string_value(value, &format!("{context} blur_mode"))?;
            blur_mode = Some(BlurMode::parse(&value).ok_or_else(|| {
                schema_error(format!("{context} blur_mode must be optimized or scene"))
            })?);
            Ok(())
        }
        "corner_radius" => {
            corner_radius = Some(parse_corner_radius(
                value,
                &format!("{context}.corner_radius"),
            )?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown {context} field `{key}`"))),
    })?;

    let policy = PopupAppearancePolicy::new(opacity, blur, blur_mode, corner_radius);
    if policy.is_empty() {
        return Err(schema_error(format!(
            "{context} requires at least one appearance property"
        )));
    }
    Ok(policy)
}
