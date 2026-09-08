use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use super::{MARGIN_MAX, ModeIndicatorPosition};
use crate::lua::{
    Candidate, boolean_value, for_each_field, integer_value, parse_color, schema_error,
    string_value,
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "mode_indicator",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.mode_indicator_seen {
                return Err(schema_error(
                    "sweets.mode_indicator may be declared only once",
                ));
            }
            candidate.mode_indicator_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "mode_indicator", |key, value| match key.as_str() {
        "enabled" => {
            let enabled = boolean_value(value, "mode_indicator.enabled")?;
            config.mode_indicator_mut().set_enabled(enabled);
            Ok(())
        }
        "background" => set_color(value, "mode_indicator.background", |color| {
            config.mode_indicator_mut().set_background(color);
        }),
        "text" => set_color(value, "mode_indicator.text", |color| {
            config.mode_indicator_mut().set_text(color);
        }),
        "accent" => set_color(value, "mode_indicator.accent", |color| {
            config.mode_indicator_mut().set_accent(color);
        }),
        "font" => {
            let font = string_value(value, "mode_indicator.font")?;
            if font.trim().is_empty() {
                return Err(schema_error("mode_indicator.font must not be empty"));
            }
            config.mode_indicator_mut().set_font(font);
            Ok(())
        }
        "position" => {
            let name = string_value(value, "mode_indicator.position")?;
            let position = ModeIndicatorPosition::parse(&name).ok_or_else(|| {
                schema_error(
                    "mode_indicator.position must be top_left, top_center, top_right, \
                     bottom_left, bottom_center, or bottom_right",
                )
            })?;
            config.mode_indicator_mut().set_position(position);
            Ok(())
        }
        "margin" => {
            let margin = integer_value(value, "mode_indicator.margin", 0, MARGIN_MAX)?;
            config.mode_indicator_mut().set_margin(margin);
            Ok(())
        }
        _ => Err(schema_error(format!(
            "unknown mode_indicator field `{key}`"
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
