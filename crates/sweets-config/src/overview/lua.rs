use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    OverviewEmpty, OverviewStyle, OverviewTile,
    lua::{
        Candidate, boolean_value, for_each_field, integer_value, number_value, parse_color,
        schema_error, string_value,
    },
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "overview",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.overview_seen {
                return Err(schema_error("sweets.overview may be declared only once"));
            }
            candidate.overview_seen = true;
            let config = candidate.config.overview_mut();
            for_each_field(table, "overview", |key, value| {
                let field = format!("overview.{key}");
                match key.as_str() {
                    "style" => {
                        config.style = match string_value(value, &field)?.as_str() {
                            "grid" => OverviewStyle::Grid,
                            "scrolling" => OverviewStyle::Scrolling,
                            _ => {
                                return Err(schema_error(
                                    "overview.style must be grid or scrolling",
                                ));
                            }
                        }
                    }
                    "columns" => config.columns = integer_value(value, &field, 0, 10)? as u8,
                    "gap" => config.gap = integer_value(value, &field, 0, 256)? as u16,
                    "max_scale" => {
                        let scale = number_value(value, &field)?;
                        if !scale.is_finite() || !(0.1..=0.9).contains(&scale) {
                            return Err(schema_error(
                                "overview.max_scale must be finite and between 0.1 and 0.9",
                            ));
                        }
                        config.max_scale = scale;
                    }
                    "empty" => {
                        config.empty = match string_value(value, &field)?.as_str() {
                            "show" => OverviewEmpty::Show,
                            "hide" => OverviewEmpty::Hide,
                            "one" => OverviewEmpty::One,
                            _ => {
                                return Err(schema_error(
                                    "overview.empty must be show, hide or one",
                                ));
                            }
                        }
                    }
                    "backdrop" => config.backdrop = color(value, &field)?,
                    "tile" => {
                        let value = string_value(value, &field)?;
                        config.tile = if value == "wallpaper" {
                            OverviewTile::Wallpaper
                        } else {
                            OverviewTile::Color(parse_color(&value).ok_or_else(|| {
                                schema_error(
                                    "overview.tile must be wallpaper, #RRGGBB or #RRGGBBAA",
                                )
                            })?)
                        };
                    }
                    "numbers" => config.numbers = boolean_value(value, &field)?,
                    "hint_keys" => {
                        let keys = string_value(value, &field)?;
                        let mut seen = [false; 26];
                        if !(2..=26).contains(&keys.len())
                            || !keys.bytes().all(|key| {
                                key.is_ascii_lowercase()
                                    && !std::mem::replace(&mut seen[usize::from(key - b'a')], true)
                            })
                        {
                            return Err(schema_error(
                                "overview.hint_keys must contain 2 to 26 unique lowercase Latin letters",
                            ));
                        }
                        config.hint_keys = [0; 26];
                        config.hint_keys[..keys.len()].copy_from_slice(keys.as_bytes());
                    }
                    "shadow" => config.shadow = boolean_value(value, &field)?,
                    "corner_radius" => {
                        config.corner_radius = integer_value(value, &field, 0, 64)? as u8
                    }
                    "selected" => config.selected = color(value, &field)?,
                    "selected_width" => {
                        config.selected_width = integer_value(value, &field, 0, 16)? as u8
                    }
                    _ => return Err(schema_error(format!("unknown overview field `{key}`"))),
                }
                Ok(())
            })
        })?,
    )
}

fn color(value: Value, field: &str) -> mlua::Result<crate::Rgba> {
    parse_color(&string_value(value, field)?)
        .ok_or_else(|| schema_error(format!("{field} must be #RRGGBB or #RRGGBBAA")))
}
