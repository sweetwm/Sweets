use mlua::{Table, Value};

use crate::{
    BorderConfig, GapsConfig, StyleOverride,
    edges::edges_value,
    lua::{boolean_value, for_each_field, integer_value, schema_error},
    window::lua::parse_corner_radius,
};

/// parses key into style when it names a style section
pub(crate) fn parse_section(
    key: &str,
    value: Value,
    style: &mut StyleOverride,
    section: &str,
) -> Option<mlua::Result<()>> {
    let path = format!("{section}.{key}");
    let parse = match key {
        "border" => parse_border,
        "gaps" => parse_gaps,
        "window" => parse_window,
        _ => return None,
    };
    Some(section_table(value, &path).and_then(|table| parse(table, style, &path)))
}

fn section_table(value: Value, path: &str) -> mlua::Result<Table> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{path} must be a table, got {}",
            value.type_name()
        )));
    };
    Ok(table)
}

fn parse_border(table: Table, style: &mut StyleOverride, path: &str) -> mlua::Result<()> {
    let mut field_seen = false;
    for_each_field(table, path, |key, value| {
        field_seen = true;
        match key.as_str() {
            "width" => {
                let width = integer_value(
                    value,
                    &format!("{path}.width"),
                    0,
                    i32::from(BorderConfig::MAX_WIDTH),
                )?;
                style.border_mut().set_width(width as u16);
                Ok(())
            }
            _ => Err(schema_error(format!("unknown {path} field `{key}`"))),
        }
    })?;
    require_field(field_seen, path)
}

fn parse_gaps(table: Table, style: &mut StyleOverride, path: &str) -> mlua::Result<()> {
    let mut field_seen = false;
    for_each_field(table, path, |key, value| {
        field_seen = true;
        match key.as_str() {
            "inner" => {
                let inner = integer_value(
                    value,
                    &format!("{path}.inner"),
                    0,
                    i32::from(GapsConfig::MAX),
                )?;
                style.gaps_mut().set_inner(inner as u16);
                Ok(())
            }
            "outer" => {
                let outer = edges_value(value, &format!("{path}.outer"))?;
                style.gaps_mut().set_outer(outer);
                Ok(())
            }
            "smart" => {
                let smart = boolean_value(value, &format!("{path}.smart"))?;
                style.gaps_mut().set_smart(smart);
                Ok(())
            }
            _ => Err(schema_error(format!("unknown {path} field `{key}`"))),
        }
    })?;
    require_field(field_seen, path)
}

fn parse_window(table: Table, style: &mut StyleOverride, path: &str) -> mlua::Result<()> {
    let mut field_seen = false;
    for_each_field(table, path, |key, value| {
        field_seen = true;
        match key.as_str() {
            "corner_radius" => {
                let radius = parse_corner_radius(value, &format!("{path}.corner_radius"))?;
                style.window_mut().set_corner_radius(radius);
                Ok(())
            }
            _ => Err(schema_error(format!("unknown {path} field `{key}`"))),
        }
    })?;
    require_field(field_seen, path)
}

fn require_field(seen: bool, path: &str) -> mlua::Result<()> {
    if seen {
        Ok(())
    } else {
        Err(schema_error(format!(
            "{path} must configure at least one field"
        )))
    }
}
