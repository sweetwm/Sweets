use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table};

use crate::lua::{
    Candidate, boolean_value, for_each_field, integer_value, schema_error, string_value,
};

const THEME_LIMIT_BYTES: usize = 128;

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "cursor",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.cursor_seen {
                return Err(schema_error("sweets.cursor may be declared only once"));
            }
            candidate.cursor_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "cursor", |key, value| match key.as_str() {
        "theme" => {
            let theme = string_value(value, "cursor.theme")?;
            validate_theme(&theme).map_err(schema_error)?;
            config.cursor_mut().set_theme(theme);
            Ok(())
        }
        "size" => {
            let size = integer_value(value, "cursor.size", 8, 128)?;
            config.cursor_mut().set_size(size as u16);
            Ok(())
        }
        "inactive_timeout" => {
            let seconds = integer_value(value, "cursor.inactive_timeout", 0, 3600)?;
            config.cursor_mut().set_inactive_timeout(seconds as u16);
            Ok(())
        }
        "hide_on_key_press" => {
            let hide = boolean_value(value, "cursor.hide_on_key_press")?;
            config.cursor_mut().set_hide_on_key_press(hide);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown cursor field `{key}`"))),
    })
}

fn validate_theme(theme: &str) -> Result<(), String> {
    if theme.is_empty() {
        return Err("cursor.theme must not be empty".to_owned());
    }
    if theme.len() > THEME_LIMIT_BYTES {
        return Err(format!(
            "cursor.theme exceeds {THEME_LIMIT_BYTES} UTF-8 bytes"
        ));
    }
    if theme == "."
        || theme == ".."
        || theme
            .chars()
            .any(|character| character.is_control() || matches!(character, '/' | '\\'))
    {
        return Err(
            "cursor.theme must be one installed theme name without path separators".to_owned(),
        );
    }
    Ok(())
}
