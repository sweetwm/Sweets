use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table};

use crate::{
    WindowConfig,
    lua::{Candidate, for_each_field, integer_value, schema_error},
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "window",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.window_seen {
                return Err(schema_error("sweets.window may be declared only once"));
            }
            candidate.window_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "window", |key, value| match key.as_str() {
        "corner_radius" => {
            let radius = integer_value(
                value,
                "window.corner_radius",
                0,
                i32::from(WindowConfig::MAX_CORNER_RADIUS),
            )?;
            config.window_mut().set_corner_radius(radius as u16);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown window field `{key}`"))),
    })
}
