use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table};

use crate::lua::{
    Candidate, boolean_value, for_each_field, parse_color, schema_error, string_value,
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "special",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.special_seen {
                return Err(schema_error("sweets.special may be declared only once"));
            }
            candidate.special_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "special", |key, value| match key.as_str() {
        "dim" => {
            let text = string_value(value, "special.dim")?;
            let color = parse_color(&text)
                .ok_or_else(|| schema_error("special.dim must be #RRGGBB or #RRGGBBAA"))?;
            config.special_mut().set_dim(color);
            Ok(())
        }
        "blur" => {
            config
                .special_mut()
                .set_blur(boolean_value(value, "special.blur")?);
            Ok(())
        }
        "hide_on_workspace_change" => {
            config
                .special_mut()
                .set_hide_on_workspace_change(boolean_value(
                    value,
                    "special.hide_on_workspace_change",
                )?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown special field `{key}`"))),
    })
}
