use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table, Value};

use crate::{
    AccelProfile, AccelSpeed, InputRule, InputSelector, InputSettings,
    lua::{Candidate, boolean_value, for_each_field, schema_error, string_value},
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "input",
        lua.create_function(move |_, arguments: MultiValue| {
            let (selector, settings) = parse(arguments)?;
            let mut candidate = candidate.borrow_mut();
            match selector {
                Some(selector) => candidate
                    .input_builder_mut()
                    .push_rule(InputRule::new(selector, settings)),
                None => candidate.input_builder_mut().push_global(settings),
            }
            .map_err(schema_error)
        })?,
    )
}

fn parse(mut arguments: MultiValue) -> mlua::Result<(Option<InputSelector>, InputSettings)> {
    let selector = match arguments.len() {
        1 => None,
        2 => {
            let value = arguments
                .pop_front()
                .ok_or_else(|| schema_error("sweets.input requires a selector"))?;
            Some(parse_selector(string_value(value, "input selector")?)?)
        }
        _ => {
            return Err(schema_error(
                "sweets.input expects a settings table or selector and settings table",
            ));
        }
    };
    let value = arguments
        .pop_front()
        .ok_or_else(|| schema_error("sweets.input requires a settings table"))?;
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "input settings must be a table, got {}",
            value.type_name()
        )));
    };
    parse_settings(table).map(|settings| (selector, settings))
}

fn parse_selector(value: String) -> mlua::Result<InputSelector> {
    match value.as_str() {
        "pointer" => Ok(InputSelector::Pointer),
        "touchpad" => Ok(InputSelector::Touchpad),
        "mouse" => Ok(InputSelector::Mouse),
        _ if value
            .strip_prefix("name:")
            .is_some_and(|name| !name.is_empty()) =>
        {
            Ok(InputSelector::Name(value))
        }
        _ => Err(schema_error(format!("invalid input selector `{value}`"))),
    }
}

fn parse_settings(table: Table) -> mlua::Result<InputSettings> {
    let mut settings = InputSettings::default();
    for_each_field(table, "input", |key, value| match key.as_str() {
        "tap" => set_bool(value, "input.tap", |value| settings.set_tap(value)),
        "tap_drag" => set_bool(value, "input.tap_drag", |value| {
            settings.set_tap_drag(value);
        }),
        "tap_drag_lock" => set_bool(value, "input.tap_drag_lock", |value| {
            settings.set_tap_drag_lock(value);
        }),
        "natural_scroll" => set_bool(value, "input.natural_scroll", |value| {
            settings.set_natural_scroll(value);
        }),
        "left_handed" => set_bool(value, "input.left_handed", |value| {
            settings.set_left_handed(value);
        }),
        "middle_emulation" => set_bool(value, "input.middle_emulation", |value| {
            settings.set_middle_emulation(value);
        }),
        "disable_while_typing" => set_bool(value, "input.disable_while_typing", |value| {
            settings.set_disable_while_typing(value);
        }),
        "accel_speed" => {
            let speed = number_value(value, "input.accel_speed")?;
            let speed = AccelSpeed::new(speed).ok_or_else(|| {
                schema_error("input.accel_speed must be finite and between -1.0 and 1.0")
            })?;
            settings.set_accel_speed(speed);
            Ok(())
        }
        "accel_profile" => {
            let profile = match string_value(value, "input.accel_profile")?.as_str() {
                "adaptive" => AccelProfile::Adaptive,
                "flat" => AccelProfile::Flat,
                value => {
                    return Err(schema_error(format!(
                        "input.accel_profile must be adaptive or flat, got `{value}`"
                    )));
                }
            };
            settings.set_accel_profile(profile);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown input field `{key}`"))),
    })?;
    Ok(settings)
}

fn set_bool(value: Value, field: &str, set: impl FnOnce(bool)) -> mlua::Result<()> {
    set(boolean_value(value, field)?);
    Ok(())
}

fn number_value(value: Value, field: &str) -> mlua::Result<f64> {
    match value {
        Value::Integer(value) => Ok(value as f64),
        Value::Number(value) => Ok(value),
        value => Err(schema_error(format!(
            "{field} must be a number, got {}",
            value.type_name()
        ))),
    }
}
