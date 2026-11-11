use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use super::RecentWindowsStyle;
use super::{
    CORNER_RADIUS_MAX, DEBOUNCE_MAX_MILLIS, ICON_SIZE_MAX, MAX_WINDOWS_LIMIT, OPEN_DELAY_MAX_MILLIS,
};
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
        "recent_windows",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.recent_windows_seen {
                return Err(schema_error(
                    "sweets.recent_windows may be declared only once",
                ));
            }
            candidate.recent_windows_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "recent_windows", |key, value| match key.as_str() {
        "style" => {
            let style = match string_value(value, "recent_windows.style")?.as_str() {
                "list" => RecentWindowsStyle::List,
                "icons" => RecentWindowsStyle::Icons,
                _ => return Err(schema_error("recent_windows.style must be list or icons")),
            };
            config.recent_windows_mut().set_style(style);
            Ok(())
        }
        "enabled" => {
            let enabled = boolean_value(value, "recent_windows.enabled")?;
            config.recent_windows_mut().set_enabled(enabled);
            Ok(())
        }
        "previews" => {
            let previews = boolean_value(value, "recent_windows.previews")?;
            config.recent_windows_mut().set_previews(previews);
            Ok(())
        }
        "debounce" => {
            let millis = integer_value(value, "recent_windows.debounce", 0, DEBOUNCE_MAX_MILLIS)?;
            config.recent_windows_mut().set_debounce(millis as u16);
            Ok(())
        }
        "open_delay" => {
            let millis =
                integer_value(value, "recent_windows.open_delay", 0, OPEN_DELAY_MAX_MILLIS)?;
            config.recent_windows_mut().set_open_delay(millis as u16);
            Ok(())
        }
        "max_windows" => {
            let windows = integer_value(value, "recent_windows.max_windows", 1, MAX_WINDOWS_LIMIT)?;
            config.recent_windows_mut().set_max_windows(windows as u8);
            Ok(())
        }
        "background" => set_color(value, "recent_windows.background", |color| {
            config.recent_windows_mut().set_background(color);
        }),
        "text" => set_color(value, "recent_windows.text", |color| {
            config.recent_windows_mut().set_text(color);
        }),
        "secondary" => set_color(value, "recent_windows.secondary", |color| {
            config.recent_windows_mut().set_secondary(color);
        }),
        "selection" => set_color(value, "recent_windows.selection", |color| {
            config.recent_windows_mut().set_selection(color);
        }),
        "font" => {
            let font = string_value(value, "recent_windows.font")?;
            if font.trim().is_empty() {
                return Err(schema_error("recent_windows.font must not be empty"));
            }
            config.recent_windows_mut().set_font(font);
            Ok(())
        }
        "icon_size" => {
            let size = integer_value(value, "recent_windows.icon_size", 0, ICON_SIZE_MAX)?;
            config.recent_windows_mut().set_icon_size(size);
            Ok(())
        }
        "corner_radius" => {
            let radius =
                integer_value(value, "recent_windows.corner_radius", 0, CORNER_RADIUS_MAX)?;
            config.recent_windows_mut().set_corner_radius(radius as u8);
            Ok(())
        }
        "selection_corner_radius" => {
            let radius = integer_value(
                value,
                "recent_windows.selection_corner_radius",
                0,
                CORNER_RADIUS_MAX,
            )?;
            config
                .recent_windows_mut()
                .set_selection_corner_radius(radius as u8);
            Ok(())
        }
        _ => Err(schema_error(format!(
            "unknown recent_windows field `{key}`"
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
