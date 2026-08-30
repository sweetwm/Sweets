use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    BorderConfig,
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
        "focused" => set_color(value, "border.focused", |color| {
            config.border_mut().set_focused(color);
        }),
        "unfocused" => set_color(value, "border.unfocused", |color| {
            config.border_mut().set_unfocused(color);
        }),
        "urgent" => set_color(value, "border.urgent", |color| {
            config.border_mut().set_urgent(color);
        }),
        _ => Err(schema_error(format!("unknown border field `{key}`"))),
    })
}

fn set_color(value: Value, field: &str, set: impl FnOnce(crate::Rgba)) -> mlua::Result<()> {
    let text = string_value(value, field)?;
    let color = parse_color(&text)
        .ok_or_else(|| schema_error(format!("{field} must be #RRGGBB or #RRGGBBAA")))?;
    set(color);
    Ok(())
}
