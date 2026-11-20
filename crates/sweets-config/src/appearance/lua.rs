use mlua::Value;

use crate::{
    BlockOutFrom, BlockOutStyle, BlurMode, DimAround, OpacityStates, PopupAppearancePolicy,
    ViewDim, ViewOpacity,
    lua::{boolean_value, for_each_field, number_value, schema_error, string_value},
    rule::lua::table_value,
    window::lua::parse_corner_radius,
};

/// parses `opacity`, which is either one number for every state or a table
/// naming them
pub(crate) fn parse_opacity_states(value: Value, field: &str) -> mlua::Result<OpacityStates> {
    let Value::Table(table) = value else {
        let opacity = parse_opacity(value, field)?;
        return Ok(OpacityStates {
            focused: Some(opacity),
            unfocused: Some(opacity),
            dragged: Some(opacity),
            fullscreen: Some(opacity),
        });
    };
    let mut states = OpacityStates::default();
    for_each_field(table, field, |key, value| match key.as_str() {
        "focused" => {
            states.focused = Some(parse_opacity(value, &format!("{field}.focused"))?);
            Ok(())
        }
        "unfocused" => {
            states.unfocused = Some(parse_opacity(value, &format!("{field}.unfocused"))?);
            Ok(())
        }
        "dragged" => {
            states.dragged = Some(parse_opacity(value, &format!("{field}.dragged"))?);
            Ok(())
        }
        "fullscreen" => {
            states.fullscreen = Some(parse_opacity(value, &format!("{field}.fullscreen"))?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown {field} field `{key}`"))),
    })?;
    if states.is_empty() {
        return Err(schema_error(format!(
            "{field} requires a focused, unfocused, dragged, or fullscreen field"
        )));
    }
    Ok(states)
}

fn parse_opacity(value: Value, field: &str) -> mlua::Result<ViewOpacity> {
    let value = number_value(value, field)?;
    ViewOpacity::new(value)
        .ok_or_else(|| schema_error(format!("{field} must be finite and between 0.0 and 1.0")))
}

pub(crate) fn parse_dim(value: Value, field: &str) -> mlua::Result<ViewDim> {
    if let Value::Boolean(false) = value {
        return Ok(ViewDim::NONE);
    }
    if let Value::String(text) = value {
        let message = || {
            schema_error(format!(
                "{field} must be a finite number between 0.0 and 1.0, #RRGGBB, #RRGGBBAA, or false"
            ))
        };
        let text = text.to_str().map_err(|_| message())?;
        return crate::lua::parse_color(&text)
            .map(ViewDim::from_color)
            .ok_or_else(message);
    }
    let value = number_value(value, field)?;
    ViewDim::new(value)
        .ok_or_else(|| schema_error(format!("{field} must be finite and between 0.0 and 1.0")))
}

/// a colour, or false to clear a dimmer an earlier rule asked for
pub(crate) fn parse_dim_around(value: Value, field: &str) -> mlua::Result<DimAround> {
    if let Value::Boolean(false) = value {
        return Ok(DimAround::NONE);
    }
    let message = || schema_error(format!("{field} must be #RRGGBB, #RRGGBBAA, or false"));
    let Value::String(text) = value else {
        return Err(message());
    };
    let text = text.to_str().map_err(|_| message())?;
    crate::lua::parse_color(&text)
        .map(DimAround::new)
        .ok_or_else(message)
}

pub(crate) fn parse_block_out_style(value: Value, field: &str) -> mlua::Result<BlockOutStyle> {
    match string_value(value, field)?.as_str() {
        "black" => Ok(BlockOutStyle::Black),
        "hide" => Ok(BlockOutStyle::Hide),
        _ => Err(schema_error(format!("{field} must be black or hide"))),
    }
}

pub(crate) fn parse_block_out_from(value: Value, field: &str) -> mlua::Result<BlockOutFrom> {
    let value = string_value(value, field)?;
    BlockOutFrom::parse(&value).ok_or_else(|| {
        schema_error(format!(
            "{field} must be none, screencast, or screen_capture"
        ))
    })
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
