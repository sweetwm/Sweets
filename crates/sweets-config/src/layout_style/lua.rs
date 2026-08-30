use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table, Value};

use crate::{
    BorderConfig, GapsConfig, LayoutKind,
    lua::{Candidate, boolean_value, for_each_field, integer_value, schema_error, string_value},
    window::lua::parse_corner_radius,
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "layout_style",
        lua.create_function(move |_, arguments: MultiValue| {
            let (layout, table) = parse_arguments(arguments)?;
            let mut candidate = candidate.borrow_mut();
            candidate.mark_layout_style_seen(layout)?;
            parse(table, layout, &mut candidate.config)
        })?,
    )
}

fn parse_arguments(mut arguments: MultiValue) -> mlua::Result<(LayoutKind, Table)> {
    if arguments.len() != 2 {
        return Err(schema_error(
            "sweets.layout_style expects exactly a layout name and style table",
        ));
    }
    let name = string_value(
        arguments
            .pop_front()
            .ok_or_else(|| schema_error("sweets.layout_style requires a layout name"))?,
        "layout style name",
    )?;
    let layout = LayoutKind::parse(&name)
        .ok_or_else(|| schema_error(format!("unknown layout `{name}` in sweets.layout_style")))?;
    let value = arguments
        .pop_front()
        .ok_or_else(|| schema_error("sweets.layout_style requires a style table"))?;
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "layout style must be a table, got {}",
            value.type_name()
        )));
    };
    Ok((layout, table))
}

fn parse(table: Table, layout: LayoutKind, config: &mut crate::Config) -> mlua::Result<()> {
    let mut border_seen = false;
    let mut gaps_seen = false;
    let mut window_seen = false;
    let section = format!("layout_style.{}", layout.name());
    for_each_field(table, &section, |key, value| match key.as_str() {
        "border" => {
            if border_seen {
                return Err(schema_error(
                    "layout style border may be declared only once",
                ));
            }
            border_seen = true;
            let Value::Table(table) = value else {
                return Err(schema_error(format!(
                    "layout style border must be a table, got {}",
                    value.type_name()
                )));
            };
            parse_border(table, layout, config)
        }
        "gaps" => {
            gaps_seen = true;
            let Value::Table(table) = value else {
                return Err(schema_error(format!(
                    "layout style gaps must be a table, got {}",
                    value.type_name()
                )));
            };
            parse_gaps(table, layout, config)
        }
        "window" => {
            window_seen = true;
            let Value::Table(table) = value else {
                return Err(schema_error(format!(
                    "layout style window must be a table, got {}",
                    value.type_name()
                )));
            };
            parse_window(table, layout, config)
        }
        _ => Err(schema_error(format!("unknown layout style field `{key}`"))),
    })?;
    if !border_seen && !gaps_seen && !window_seen {
        return Err(schema_error(
            "layout style must configure at least one appearance section",
        ));
    }
    Ok(())
}

fn parse_window(table: Table, layout: LayoutKind, config: &mut crate::Config) -> mlua::Result<()> {
    let mut field_seen = false;
    let section = format!("layout_style.{}.window", layout.name());
    for_each_field(table, &section, |key, value| {
        field_seen = true;
        match key.as_str() {
            "corner_radius" => {
                let radius = parse_corner_radius(
                    value,
                    &format!("layout_style.{}.window.corner_radius", layout.name()),
                )?;
                config
                    .layout_styles_mut()
                    .get_mut(layout)
                    .window_mut()
                    .set_corner_radius(radius);
                Ok(())
            }
            _ => Err(schema_error(format!(
                "unknown layout style window field `{key}`"
            ))),
        }
    })?;
    if !field_seen {
        return Err(schema_error(
            "layout style window must configure at least one field",
        ));
    }
    Ok(())
}

fn parse_gaps(table: Table, layout: LayoutKind, config: &mut crate::Config) -> mlua::Result<()> {
    let mut field_seen = false;
    let section = format!("layout_style.{}.gaps", layout.name());
    for_each_field(table, &section, |key, value| {
        field_seen = true;
        match key.as_str() {
            "inner" => {
                let inner = integer_value(
                    value,
                    &format!("layout_style.{}.gaps.inner", layout.name()),
                    0,
                    i32::from(GapsConfig::MAX),
                )?;
                config
                    .layout_styles_mut()
                    .get_mut(layout)
                    .gaps_mut()
                    .set_inner(inner as u16);
                Ok(())
            }
            "outer" => {
                let outer = integer_value(
                    value,
                    &format!("layout_style.{}.gaps.outer", layout.name()),
                    0,
                    i32::from(GapsConfig::MAX),
                )?;
                config
                    .layout_styles_mut()
                    .get_mut(layout)
                    .gaps_mut()
                    .set_outer(outer as u16);
                Ok(())
            }
            "smart" => {
                let smart =
                    boolean_value(value, &format!("layout_style.{}.gaps.smart", layout.name()))?;
                config
                    .layout_styles_mut()
                    .get_mut(layout)
                    .gaps_mut()
                    .set_smart(smart);
                Ok(())
            }
            _ => Err(schema_error(format!(
                "unknown layout style gaps field `{key}`"
            ))),
        }
    })?;
    if !field_seen {
        return Err(schema_error(
            "layout style gaps must configure at least one field",
        ));
    }
    Ok(())
}

fn parse_border(table: Table, layout: LayoutKind, config: &mut crate::Config) -> mlua::Result<()> {
    let mut width_seen = false;
    let section = format!("layout_style.{}.border", layout.name());
    for_each_field(table, &section, |key, value| match key.as_str() {
        "width" => {
            width_seen = true;
            let width = integer_value(
                value,
                &format!("layout_style.{}.border.width", layout.name()),
                0,
                i32::from(BorderConfig::MAX_WIDTH),
            )?;
            config
                .layout_styles_mut()
                .get_mut(layout)
                .border_mut()
                .set_width(width as u16);
            Ok(())
        }
        _ => Err(schema_error(format!(
            "unknown layout style border field `{key}`"
        ))),
    })?;
    if !width_seen {
        return Err(schema_error(
            "layout style border must configure at least one field",
        ));
    }
    Ok(())
}
