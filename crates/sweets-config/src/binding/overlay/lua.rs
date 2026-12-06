use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use super::COLUMNS_MAX;
use crate::lua::{
    Candidate, for_each_field, integer_value, parse_color, schema_error, string_value,
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "bindings_overlay",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.bindings_overlay_seen {
                return Err(schema_error(
                    "sweets.bindings_overlay may be declared only once",
                ));
            }
            candidate.bindings_overlay_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "bindings_overlay", |key, value| match key.as_str() {
        "columns" => {
            let columns = integer_value(value, "bindings_overlay.columns", 1, COLUMNS_MAX)?;
            // the range check above keeps the value inside `u8`
            config.bindings_overlay_mut().set_columns(columns as u8);
            Ok(())
        }
        "background" => set_color(value, "bindings_overlay.background", |color| {
            config.bindings_overlay_mut().set_background(color);
        }),
        "text" => set_color(value, "bindings_overlay.text", |color| {
            config.bindings_overlay_mut().set_text(color);
        }),
        "category_color" => set_color(value, "bindings_overlay.category_color", |color| {
            config.bindings_overlay_mut().set_category_color(color);
        }),
        "accent" => set_color(value, "bindings_overlay.accent", |color| {
            config.bindings_overlay_mut().set_accent(color);
        }),
        "font" => {
            let font = string_value(value, "bindings_overlay.font")?;
            if font.trim().is_empty() {
                return Err(schema_error("bindings_overlay.font must not be empty"));
            }
            config.bindings_overlay_mut().set_font(font);
            Ok(())
        }
        _ => Err(schema_error(format!(
            "unknown bindings_overlay field `{key}`"
        ))),
    })
}

fn set_color(value: Value, field: &str, set: impl FnOnce(crate::Rgba)) -> mlua::Result<()> {
    let text = string_value(value, field)?;
    let color = parse_color(&text)
        .ok_or_else(|| schema_error(format!("{field} must be #RRGGBB or #RRGGBBAA")))?;
    set(color);
    Ok(())
}
