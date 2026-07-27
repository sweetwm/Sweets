use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    GapsConfig,
    lua::{Candidate, for_each_field, integer_value, schema_error},
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "gaps",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.gaps_seen {
                return Err(schema_error("sweets.gaps may be declared only once"));
            }
            candidate.gaps_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn boolean_value(value: Value, field: &str) -> mlua::Result<bool> {
    let Value::Boolean(value) = value else {
        return Err(schema_error(format!(
            "{field} must be a boolean, got {}",
            value.type_name()
        )));
    };
    Ok(value)
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "gaps", |key, value| match key.as_str() {
        "inner" => {
            let gap = integer_value(value, "gaps.inner", 0, i32::from(GapsConfig::MAX))?;
            config.gaps_mut().set_inner(gap as u16);
            Ok(())
        }
        "outer" => {
            let gap = integer_value(value, "gaps.outer", 0, i32::from(GapsConfig::MAX))?;
            config.gaps_mut().set_outer(gap as u16);
            Ok(())
        }
        "smart" => {
            config
                .gaps_mut()
                .set_smart(boolean_value(value, "gaps.smart")?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown gaps field `{key}`"))),
    })
}
