use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table, Value};

use crate::{
    LayoutKind,
    lua::{Candidate, for_each_field, schema_error, string_value},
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
    let section = format!("layout_style.{}", layout.name());
    let style = config.layout_styles_mut().get_mut(layout);
    for_each_field(table, &section, |key, value| {
        crate::style::lua::parse_section(&key, value, style, &section)
            .unwrap_or_else(|| Err(schema_error(format!("unknown layout style field `{key}`"))))
    })?;
    if style.is_empty() {
        return Err(schema_error(
            "layout style must configure at least one appearance section",
        ));
    }
    Ok(())
}
