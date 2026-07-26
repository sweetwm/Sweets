use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table, Value};

use crate::lua::{Candidate, integer_value, schema_error, string_value};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    let monitors = Rc::clone(&candidate);
    sweets.set(
        "monitor",
        lua.create_function(move |_, arguments: MultiValue| {
            let (name, position) = parse_monitor(arguments)?;
            monitors
                .borrow_mut()
                .output_builder_mut()
                .push_monitor(name, position)
                .map_err(schema_error)
        })?,
    )?;

    sweets.set(
        "workspace",
        lua.create_function(move |_, arguments: MultiValue| {
            let (number, monitor) = parse_workspace(arguments)?;
            candidate
                .borrow_mut()
                .output_builder_mut()
                .push_workspace(number, monitor)
                .map_err(schema_error)
        })?,
    )
}

fn parse_monitor(mut arguments: MultiValue) -> mlua::Result<(String, (i32, i32))> {
    if arguments.len() != 2 {
        return Err(schema_error(
            "sweets.monitor expects exactly a name and rule table",
        ));
    }
    let name = string_value(
        arguments
            .pop_front()
            .ok_or_else(|| schema_error("sweets.monitor requires a name"))?,
        "monitor name",
    )?;
    let table = table_value(
        arguments
            .pop_front()
            .ok_or_else(|| schema_error("sweets.monitor requires a rule table"))?,
        "monitor rule",
    )?;
    let mut position = None;
    for_each_string_field(table, "monitor", |key, value| match key.as_str() {
        "position" => {
            position = Some(parse_position(value)?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown monitor field `{key}`"))),
    })?;
    let position =
        position.ok_or_else(|| schema_error("monitor rule requires a position field"))?;
    Ok((name, position))
}

fn parse_workspace(mut arguments: MultiValue) -> mlua::Result<(u8, String)> {
    if arguments.len() != 2 {
        return Err(schema_error(
            "sweets.workspace expects exactly a number and rule table",
        ));
    }
    let number = integer_value(
        arguments
            .pop_front()
            .ok_or_else(|| schema_error("sweets.workspace requires a number"))?,
        "workspace number",
        1,
        10,
    )? as u8;
    let table = table_value(
        arguments
            .pop_front()
            .ok_or_else(|| schema_error("sweets.workspace requires a rule table"))?,
        "workspace rule",
    )?;
    let mut monitor = None;
    for_each_string_field(table, "workspace", |key, value| match key.as_str() {
        "monitor" => {
            monitor = Some(string_value(value, "workspace monitor")?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown workspace field `{key}`"))),
    })?;
    let monitor = monitor.ok_or_else(|| schema_error("workspace rule requires a monitor field"))?;
    Ok((number, monitor))
}

fn parse_position(value: Value) -> mlua::Result<(i32, i32)> {
    let table = table_value(value, "monitor position")?;
    if table.raw_len() != 2 {
        return Err(schema_error(
            "monitor position must contain exactly two integers",
        ));
    }
    let mut fields = 0;
    table.for_each::<Value, Value>(|key, _| {
        fields += 1;
        let Value::Integer(index) = key else {
            return Err(schema_error(
                "monitor position keys must be consecutive integers",
            ));
        };
        if !(1..=2).contains(&index) {
            return Err(schema_error(
                "monitor position keys must be consecutive integers",
            ));
        }
        Ok(())
    })?;
    if fields != 2 {
        return Err(schema_error("monitor position must not contain holes"));
    }
    let x = integer_value(
        table.raw_get::<Value>(1)?,
        "monitor position x",
        i32::MIN,
        i32::MAX,
    )?;
    let y = integer_value(
        table.raw_get::<Value>(2)?,
        "monitor position y",
        i32::MIN,
        i32::MAX,
    )?;
    Ok((x, y))
}

fn table_value(value: Value, field: &str) -> mlua::Result<Table> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{field} must be a table, got {}",
            value.type_name()
        )));
    };
    Ok(table)
}

fn for_each_string_field(
    table: Table,
    section: &str,
    mut visit: impl FnMut(String, Value) -> mlua::Result<()>,
) -> mlua::Result<()> {
    let mut fields = 0;
    table.for_each::<Value, Value>(|key, value| {
        fields += 1;
        if fields > 32 {
            return Err(schema_error(format!(
                "{section} exceeds the 32-field limit"
            )));
        }
        let key = string_value(key, &format!("{section} field name"))?;
        visit(key, value)
    })
}
