use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    BorderConfig, BorderOverride, BorderPaint, BorderWidthOverride, Rgba,
    lua::{
        Candidate, boolean_value, for_each_field, integer_value, parse_color, schema_error,
        string_value,
    },
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "border",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.border_seen {
                return Err(schema_error("sweets.border may be declared only once"));
            }
            candidate.border_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "border", |key, value| match key.as_str() {
        "width" => {
            let width =
                integer_value(value, "border.width", 0, i32::from(BorderConfig::MAX_WIDTH))?;
            config.border_mut().set_width(width as u16);
            Ok(())
        }
        "smart" => {
            config
                .border_mut()
                .set_smart(boolean_value(value, "border.smart")?);
            Ok(())
        }
        "focused" => set_paint(value, "border.focused", |paint| {
            config.border_mut().set_focused(paint);
        }),
        "unfocused" => set_paint(value, "border.unfocused", |paint| {
            config.border_mut().set_unfocused(paint);
        }),
        "urgent" => set_paint(value, "border.urgent", |paint| {
            config.border_mut().set_urgent(paint);
        }),
        "unresponsive" => set_paint(value, "border.unresponsive", |paint| {
            config.border_mut().set_unresponsive(paint);
        }),
        "pinned" => set_paint(value, "border.pinned", |paint| {
            config.border_mut().set_pinned(paint);
        }),
        "above" => set_paint(value, "border.above", |paint| {
            config.border_mut().set_above(paint);
        }),
        "captured" => set_paint(value, "border.captured", |paint| {
            config.border_mut().set_captured(paint);
        }),
        _ => Err(schema_error(format!("unknown border field `{key}`"))),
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

fn set_paint(value: Value, field: &str, set: impl FnOnce(BorderPaint)) -> mlua::Result<()> {
    set(parse_paint(value, field)?);
    Ok(())
}

/// parses a paint, which is either one colour string or a table listing
/// its gradient stops with an optional `angle`
pub(crate) fn parse_paint(value: Value, field: &str) -> mlua::Result<BorderPaint> {
    let Value::Table(table) = value else {
        return Ok(BorderPaint::solid(parse_stop(value, field)?));
    };
    let mut stops: Vec<Option<Rgba>> = Vec::new();
    let mut angle = None;
    let mut seen = 0usize;
    table.for_each::<Value, Value>(|key, value| {
        seen += 1;
        if seen > BorderPaint::MAX_STOPS + 1 {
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
            _ => Err(schema_error(format!(
                "{field} takes gradient stops and an optional angle"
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
    BorderPaint::gradient(&stops, angle.unwrap_or(0)).ok_or_else(|| stop_count_error(field))
}

fn stop_count_error(field: &str) -> mlua::Error {
    schema_error(format!(
        "{field} takes 1 to {} gradient stops and an optional angle",
        BorderPaint::MAX_STOPS
    ))
}

fn parse_stop(value: Value, field: &str) -> mlua::Result<Rgba> {
    let text = string_value(value, field)?;
    parse_color(&text).ok_or_else(|| schema_error(format!("{field} must be #RRGGBB or #RRGGBBAA")))
}
