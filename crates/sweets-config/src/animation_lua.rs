use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    AnimationCurve, AnimationDuration, AnimationSpec, WindowOpenAnimationType, WindowOpenScale,
    WorkspaceAnimationDirection,
    lua::{
        Candidate, boolean_value, for_each_field, integer_value, number_value, schema_error,
        string_value,
    },
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "animations",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.animations_seen {
                return Err(schema_error("sweets.animations may be declared only once"));
            }
            candidate.animations_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    let mut next = config.animations();
    for_each_field(table, "animations", |key, value| match key.as_str() {
        "enabled" => {
            next.set_enabled(boolean_value(value, "animations.enabled")?);
            Ok(())
        }
        "workspace_switch" => parse_workspace(
            table_value(value, "animations.workspace_switch")?,
            next.workspace_switch_mut(),
        ),
        "window_open" => parse_window_open(
            table_value(value, "animations.window_open")?,
            next.window_open_mut(),
        ),
        "window_move" => parse_common(
            table_value(value, "animations.window_move")?,
            "animations.window_move",
            next.window_move_mut(),
        ),
        "window_resize" => parse_common(
            table_value(value, "animations.window_resize")?,
            "animations.window_resize",
            next.window_resize_mut(),
        ),
        "window_close" => parse_common(
            table_value(value, "animations.window_close")?,
            "animations.window_close",
            next.window_close_mut(),
        ),
        _ => Err(schema_error(format!("unknown animations field `{key}`"))),
    })?;
    *config.animations_mut() = next;
    Ok(())
}

fn parse_workspace(table: Table, spec: &mut crate::WorkspaceAnimationSpec) -> mlua::Result<()> {
    for_each_field(
        table,
        "animations.workspace_switch",
        |key, value| match key.as_str() {
            "enabled" | "duration" | "curve" => parse_common_field(
                &key,
                value,
                "animations.workspace_switch",
                spec.animation_mut(),
            ),
            "direction" => {
                let value = string_value(value, "animations.workspace_switch.direction")?;
                let direction = WorkspaceAnimationDirection::parse(&value).ok_or_else(|| {
                    schema_error(
                        "animations.workspace_switch.direction must be auto, horizontal, or vertical",
                    )
                })?;
                spec.set_direction(direction);
                Ok(())
            }
            _ => Err(schema_error(format!(
                "unknown animations.workspace_switch field `{key}`"
            ))),
        },
    )
}

fn parse_window_open(table: Table, spec: &mut crate::WindowOpenAnimationSpec) -> mlua::Result<()> {
    for_each_field(table, "animations.window_open", |key, value| {
        match key.as_str() {
            "enabled" | "duration" | "curve" => {
                parse_common_field(&key, value, "animations.window_open", spec.animation_mut())
            }
            "type" => {
                let value = string_value(value, "animations.window_open.type")?;
                let effect = WindowOpenAnimationType::parse(&value).ok_or_else(|| {
                    schema_error("animations.window_open.type must be fade or zoom")
                })?;
                spec.set_effect(effect);
                Ok(())
            }
            "initial_scale" => {
                let value = number_value(value, "animations.window_open.initial_scale")?;
                let scale = WindowOpenScale::new(value).ok_or_else(|| {
                    schema_error(
                        "animations.window_open.initial_scale must be finite and between 0.1 and 1.0",
                    )
                })?;
                spec.set_initial_scale(scale);
                Ok(())
            }
            _ => Err(schema_error(format!(
                "unknown animations.window_open field `{key}`"
            ))),
        }
    })
}

fn parse_common(table: Table, section: &str, spec: &mut AnimationSpec) -> mlua::Result<()> {
    for_each_field(table, section, |key, value| {
        parse_common_field(&key, value, section, spec)
    })
}

fn parse_common_field(
    key: &str,
    value: Value,
    section: &str,
    spec: &mut AnimationSpec,
) -> mlua::Result<()> {
    match key {
        "enabled" => {
            spec.set_enabled(boolean_value(value, &format!("{section}.enabled"))?);
            Ok(())
        }
        "duration" => {
            let milliseconds = integer_value(
                value,
                &format!("{section}.duration"),
                i32::from(AnimationDuration::MIN_MS),
                i32::from(AnimationDuration::MAX_MS),
            )? as u16;
            let duration = AnimationDuration::new(milliseconds).ok_or_else(|| {
                schema_error(format!(
                    "{section}.duration must be between 0 and {}",
                    AnimationDuration::MAX_MS
                ))
            })?;
            spec.set_duration(duration);
            Ok(())
        }
        "curve" => {
            let value = string_value(value, &format!("{section}.curve"))?;
            spec.set_curve(parse_curve(&value, section)?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown {section} field `{key}`"))),
    }
}

fn parse_curve(value: &str, section: &str) -> mlua::Result<AnimationCurve> {
    let mut points = [0.0; 4];
    let mut parts = value.split(',');
    for (index, point) in points.iter_mut().enumerate() {
        let Some(component) = parts.next() else {
            return Err(curve_error(section));
        };
        let component = component.trim();
        if component.is_empty() {
            return Err(curve_error(section));
        }
        *point = component.parse::<f64>().map_err(|_| curve_error(section))?;
        if index == 3 && parts.next().is_some() {
            return Err(curve_error(section));
        }
    }
    AnimationCurve::new(points[0], points[1], points[2], points[3]).ok_or_else(|| {
        schema_error(format!(
            "{section}.curve requires finite x1,y1,x2,y2 with x values in 0.0..=1.0 and y values in -4.0..=4.0"
        ))
    })
}

fn curve_error(section: &str) -> mlua::Error {
    schema_error(format!(
        "{section}.curve must be exactly four comma-separated numbers: x1,y1,x2,y2"
    ))
}

fn table_value(value: Value, field: &str) -> mlua::Result<Table> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{field} must be a table, got {}",
            value.type_name()
        )));
    };
    Ok(table)
}
