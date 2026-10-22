use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table};

use crate::{
    binding::lua::parse_direct_command,
    lua::{Candidate, schema_error, string_value},
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    let environment = Rc::clone(&candidate);
    sweets.set(
        "env",
        lua.create_function(move |_, mut arguments: MultiValue| {
            if arguments.len() != 2 {
                return Err(schema_error("sweets.env expects exactly a name and value"));
            }
            let Some(name) = arguments.pop_front() else {
                return Err(schema_error("sweets.env requires a variable name"));
            };
            let Some(value) = arguments.pop_front() else {
                return Err(schema_error("sweets.env requires a variable value"));
            };
            let name = string_value(name, "environment variable name")?;
            let value = string_value(value, "environment variable value")?;
            environment
                .borrow_mut()
                .session_builder_mut()
                .push_environment(name, Some(value))
                .map_err(schema_error)
        })?,
    )?;

    let environment = Rc::clone(&candidate);
    sweets.set(
        "unset_env",
        lua.create_function(move |_, mut arguments: MultiValue| {
            if arguments.len() != 1 {
                return Err(schema_error("sweets.unset_env expects exactly one name"));
            }
            let Some(name) = arguments.pop_front() else {
                return Err(schema_error("sweets.unset_env requires a variable name"));
            };
            let name = string_value(name, "environment variable name")?;
            environment
                .borrow_mut()
                .session_builder_mut()
                .push_environment(name, None)
                .map_err(schema_error)
        })?,
    )?;

    sweets.set(
        "exec_once",
        lua.create_function(move |_, mut arguments: MultiValue| {
            if arguments.len() != 1 {
                return Err(schema_error(
                    "sweets.exec_once expects exactly one direct argv table",
                ));
            }
            let Some(value) = arguments.pop_front() else {
                return Err(schema_error("sweets.exec_once requires an argv table"));
            };
            let command = parse_direct_command(value, "exec_once")?;
            candidate
                .borrow_mut()
                .session_builder_mut()
                .push_startup(command)
                .map_err(schema_error)
        })?,
    )
}
