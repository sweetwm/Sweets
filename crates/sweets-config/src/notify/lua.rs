use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::lua::{Candidate, for_each_field, parse_color, schema_error, string_value};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "notify",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.notify_seen {
                return Err(schema_error("sweets.notify may be declared only once"));
            }
            candidate.notify_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "notify", |key, value| match key.as_str() {
        "background" => set_color(value, "notify.background", |color| {
            config.notify_mut().set_background(color);
        }),
        "text" => set_color(value, "notify.text", |color| {
            config.notify_mut().set_text(color);
        }),
        "accent" => set_color(value, "notify.accent", |color| {
            config.notify_mut().set_accent(color);
        }),
        "position" => {
            let position = string_value(value, "notify.position")?;
            let position = match position.as_str() {
                "top" => super::NotifyPosition::Top,
                "bottom" => super::NotifyPosition::Bottom,
                _ => return Err(schema_error("notify.position must be top or bottom")),
            };
            config.notify_mut().set_position(position);
            Ok(())
        }
        "font" => {
            let font = string_value(value, "notify.font")?;
            if font.trim().is_empty() {
                return Err(schema_error("notify.font must not be empty"));
            }
            config.notify_mut().set_font(font);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown notify field `{key}`"))),
    })
}

fn set_color(value: Value, field: &str, set: impl FnOnce(crate::Rgba)) -> mlua::Result<()> {
    let text = string_value(value, field)?;
    let color = parse_color(&text)
        .ok_or_else(|| schema_error(format!("{field} must be #RRGGBB or #RRGGBBAA")))?;
    set(color);
    Ok(())
}
