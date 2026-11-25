use crate::lua::{
    Candidate, boolean_value, for_each_field, integer_value, parse_color, schema_error,
    string_value,
};
use mlua::{Lua, Table, Value};
use std::{cell::RefCell, rc::Rc, sync::Arc};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "tabs",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.tabs_seen {
                return Err(schema_error("sweets.tabs may be declared only once"));
            }
            candidate.tabs_seen = true;
            for_each_field(table, "tabs", |key, value| {
                let config = candidate.config.tabs_mut();
                match key.as_str() {
                    "new_window" => {
                        config.new_window = match string_value(value, "tabs.new_window")?.as_str() {
                            "tile" => super::TabNewWindow::Tile,
                            "group" => super::TabNewWindow::Group,
                            _ => return Err(schema_error("tabs.new_window must be tile or group")),
                        };
                    }
                    "new_tab_position" => {
                        config.new_tab_position =
                            match string_value(value, "tabs.new_tab_position")?.as_str() {
                                "next" => super::NewTabPosition::Next,
                                "end" => super::NewTabPosition::End,
                                _ => {
                                    return Err(schema_error(
                                        "tabs.new_tab_position must be next or end",
                                    ));
                                }
                            };
                    }
                    "font" => {
                        let font = string_value(value, "tabs.font")?;
                        if font.trim().is_empty() {
                            return Err(schema_error("tabs.font must not be empty"));
                        }
                        config.font = font.into();
                    }
                    "titles" => config.titles = boolean_value(value, "tabs.titles")?,
                    "icons" => config.icons = boolean_value(value, "tabs.icons")?,
                    "middle_click_close" => {
                        config.middle_click_close = boolean_value(value, "tabs.middle_click_close")?
                    }
                    "scroll_to_switch" => {
                        config.scroll_to_switch = boolean_value(value, "tabs.scroll_to_switch")?
                    }
                    "align" => {
                        config.align = match string_value(value, "tabs.align")?.as_str() {
                            "left" => super::TabAlign::Left,
                            "center" => super::TabAlign::Center,
                            _ => return Err(schema_error("tabs.align must be left or center")),
                        };
                    }
                    "text" => {
                        let Value::Table(colors) = value else {
                            return Err(schema_error("tabs.text must be a table"));
                        };
                        for_each_field(colors, "tabs.text", |state, value| {
                            let index = match state.as_str() {
                                "focused" => 0,
                                "active" => 1,
                                "inactive" => 2,
                                "urgent" => 3,
                                _ => {
                                    return Err(schema_error(format!(
                                        "unknown tabs.text field `{state}`"
                                    )));
                                }
                            };
                            config.text[index] =
                                parse_color(&string_value(value, &format!("tabs.text.{state}"))?)
                                    .ok_or_else(|| {
                                    schema_error(format!(
                                        "tabs.text.{state} must be #RRGGBB or #RRGGBBAA"
                                    ))
                                })?;
                            Ok(())
                        })?;
                    }
                    "position" => {
                        config.position = match string_value(value, "tabs.position")?.as_str() {
                            "top" => super::TabBarPosition::Top,
                            "bottom" => super::TabBarPosition::Bottom,
                            _ => return Err(schema_error("tabs.position must be top or bottom")),
                        };
                    }
                    "height" => config.height = integer_value(value, "tabs.height", 1, 128)? as u16,
                    "gap" => config.gap = integer_value(value, "tabs.gap", 0, 64)? as u16,
                    "spacing" => {
                        config.spacing = integer_value(value, "tabs.spacing", 0, 64)? as u16
                    }
                    "corner_radius" => {
                        config.corner_radius =
                            integer_value(value, "tabs.corner_radius", 0, 64)? as u16
                    }
                    "hide_when_single" => {
                        config.hide_when_single = boolean_value(value, "tabs.hide_when_single")?
                    }
                    "border" => {
                        let Value::Table(border) = value else {
                            return Err(schema_error("tabs.border must be a table"));
                        };
                        for_each_field(border, "tabs.border", |field, value| {
                            match field.as_str() {
                                "width" => {
                                    config.border_width = integer_value(
                                        value,
                                        "tabs.border.width",
                                        0,
                                        i32::from(crate::BorderConfig::MAX_WIDTH),
                                    )?
                                        as u16;
                                }
                                "color" => {
                                    config.border_color = crate::border::lua::parse_paint(
                                        value,
                                        "tabs.border.color",
                                    )?;
                                }
                                _ => {
                                    return Err(schema_error(format!(
                                        "unknown tabs.border field `{field}`"
                                    )));
                                }
                            }
                            Ok(())
                        })?;
                    }
                    "colors" => {
                        let Value::Table(colors) = value else {
                            return Err(schema_error("tabs.colors must be a table"));
                        };
                        for_each_field(colors, "tabs.colors", |state, value| {
                            let paint = crate::border::lua::parse_paint(
                                value,
                                &format!("tabs.colors.{state}"),
                            )?;
                            match state.as_str() {
                                "focused" => config.focused = paint,
                                "active" => config.active = paint,
                                "inactive" => config.inactive = paint,
                                "urgent" => config.urgent = paint,
                                _ => {
                                    return Err(schema_error(format!(
                                        "unknown tabs.colors field `{state}`"
                                    )));
                                }
                            }
                            Ok(())
                        })?;
                    }
                    "locked" => {
                        let Value::Table(locked) = value else {
                            return Err(schema_error("tabs.locked must be a table"));
                        };
                        for_each_field(locked, "tabs.locked", |state, value| {
                            let paints =
                                Arc::make_mut(config.locked.get_or_insert_with(Arc::default));
                            let paint = match state.as_str() {
                                "focused" => &mut paints.focused,
                                "active" => &mut paints.active,
                                "inactive" => &mut paints.inactive,
                                _ => {
                                    return Err(schema_error(format!(
                                        "unknown tabs.locked field `{state}`"
                                    )));
                                }
                            };
                            *paint = Some(crate::border::lua::parse_paint(
                                value,
                                &format!("tabs.locked.{state}"),
                            )?);
                            Ok(())
                        })?;
                    }
                    _ => return Err(schema_error(format!("unknown tabs field `{key}`"))),
                }
                Ok(())
            })
        })?,
    )
}
