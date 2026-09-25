use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    CornerRadius, WindowConfig,
    lua::{Candidate, for_each_field, integer_value, schema_error, string_value},
};

use super::ModalParentFocus;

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
        "modal_parent" => {
            let Value::Table(table) = value else {
                return Err(schema_error("window.modal_parent must be a table"));
            };
            for_each_field(table, "window.modal_parent", |key, value| {
                match key.as_str() {
                    "dim" => {
                        let dim =
                            crate::appearance::lua::parse_dim(value, "window.modal_parent.dim")?;
                        config.window_mut().modal_parent.set_dim(dim);
                        Ok(())
                    }
                    "focus" => {
                        let focus = string_value(value, "window.modal_parent.focus")?;
                        let focus = match focus.as_str() {
                            "parent" => ModalParentFocus::Parent,
                            "dialog" => ModalParentFocus::Dialog,
                            _ => {
                                return Err(schema_error(
                                    "window.modal_parent.focus must be parent or dialog",
                                ));
                            }
                        };
                        config.window_mut().modal_parent.set_focus(focus);
                        Ok(())
                    }
                    _ => Err(schema_error(format!(
                        "unknown window.modal_parent field `{key}`"
                    ))),
                }
            })
        }
        _ => Err(schema_error(format!("unknown window field `{key}`"))),
    })
}

/// parses one radius for every corner, or a table naming any subset of them
pub(crate) fn parse_corner_radius(value: Value, field: &str) -> mlua::Result<CornerRadius> {
    let Value::Table(table) = value else {
        return parse_corner(value, field).map(CornerRadius::uniform);
    };
    let mut radius = CornerRadius::default();
    for_each_field(table, field, |key, value| {
        let corner = match key.as_str() {
            "top_left" => &mut radius.top_left,
            "top_right" => &mut radius.top_right,
            "bottom_right" => &mut radius.bottom_right,
            "bottom_left" => &mut radius.bottom_left,
            _ => return Err(schema_error(format!("unknown {field} field `{key}`"))),
        };
        *corner = parse_corner(value, &format!("{field}.{key}"))?;
        Ok(())
    })?;
    Ok(radius)
}

fn parse_corner(value: Value, field: &str) -> mlua::Result<u16> {
    integer_value(value, field, 0, i32::from(WindowConfig::MAX_CORNER_RADIUS))
        .map(|radius| radius as u16)
}
