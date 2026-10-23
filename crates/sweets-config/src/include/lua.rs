use std::{cell::RefCell, rc::Rc};

use mlua::{ChunkMode, Lua, MultiValue, Table, Value};

use crate::lua::{boolean_value, for_each_field, schema_error, string_value};

use super::SourceLoader;

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    sources: Option<Rc<RefCell<SourceLoader>>>,
) -> mlua::Result<()> {
    let Some(sources) = sources else {
        return sweets.set(
            "include",
            lua.create_function(|_, _: Value| {
                Err::<(), _>(schema_error(
                    "sweets.include requires a configuration loaded from a file",
                ))
            })?,
        );
    };
    sweets.set(
        "include",
        lua.create_function(move |lua, mut arguments: MultiValue| {
            if !(1..=2).contains(&arguments.len()) {
                return Err(schema_error(
                    "sweets.include expects a path and optional options table",
                ));
            }
            let argument =
                string_value(arguments.pop_front().unwrap_or(Value::Nil), "include path")?;
            let mut optional = false;
            if let Some(options) = arguments.pop_front() {
                let Value::Table(table) = options else {
                    return Err(schema_error("include options must be a table"));
                };
                for_each_field(table, "include options", |key, value| match key.as_str() {
                    "optional" => {
                        optional = boolean_value(value, "include.optional")?;
                        Ok(())
                    }
                    _ => Err(schema_error(format!("unknown include option `{key}`"))),
                })?;
            }
            let Some(source) = sources
                .borrow_mut()
                .enter_include(&argument, optional)
                .map_err(schema_error)?
            else {
                return Ok(());
            };
            let result = lua
                .load(&source.bytes)
                .set_name(source.canonical.to_string_lossy())
                .set_mode(ChunkMode::Text)
                .exec();
            if result.is_err() {
                sources.borrow_mut().mark_failure(&source.canonical);
            }
            sources.borrow_mut().leave();
            result
        })?,
    )
}
