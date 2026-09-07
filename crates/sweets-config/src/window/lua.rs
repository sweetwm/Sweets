use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    CornerRadius, WindowConfig,
    lua::{Candidate, for_each_field, integer_value, schema_error},
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "window",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.window_seen {
                return Err(schema_error("sweets.window may be declared only once"));
            }
            candidate.window_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "window", |key, value| match key.as_str() {
        "corner_radius" => {
            let radius = parse_corner_radius(value, "window.corner_radius")?;
            config.window_mut().set_corner_radius(radius);
            Ok(())
        }
        "opacity" => {
            let states = crate::appearance::lua::parse_opacity_states(value, "window.opacity")?;
            config.window_mut().set_opacity(states);
            Ok(())
        }
        "dim_inactive" => {
            let dim = crate::appearance::lua::parse_dim(value, "window.dim_inactive")?;
            config.window_mut().set_dim_inactive(dim);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown window field `{key}`"))),
    })
}

pub(crate) fn parse_corner_radius(value: Value, field: &str) -> mlua::Result<CornerRadius> {
    let Value::Table(table) = value else {
        return parse_corner(value, field).map(CornerRadius::uniform);
    };
    let mut top_left = None;
    let mut top_right = None;
    let mut bottom_right = None;
    let mut bottom_left = None;
    for_each_field(table, field, |key, value| match key.as_str() {
        "top_left" => {
            top_left = Some(parse_corner(value, &format!("{field}.top_left"))?);
            Ok(())
        }
        "top_right" => {
            top_right = Some(parse_corner(value, &format!("{field}.top_right"))?);
            Ok(())
        }
        "bottom_right" => {
            bottom_right = Some(parse_corner(value, &format!("{field}.bottom_right"))?);
            Ok(())
        }
        "bottom_left" => {
            bottom_left = Some(parse_corner(value, &format!("{field}.bottom_left"))?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown {field} field `{key}`"))),
    })?;
    let require = |value: Option<u16>, name: &str| {
        value.ok_or_else(|| schema_error(format!("{field} requires a {name} field")))
    };
    Ok(CornerRadius::from_corners([
        require(top_left, "top_left")?,
        require(top_right, "top_right")?,
        require(bottom_right, "bottom_right")?,
        require(bottom_left, "bottom_left")?,
    ]))
}

fn parse_corner(value: Value, field: &str) -> mlua::Result<u16> {
    integer_value(value, field, 0, i32::from(WindowConfig::MAX_CORNER_RADIUS))
        .map(|radius| radius as u16)
}
