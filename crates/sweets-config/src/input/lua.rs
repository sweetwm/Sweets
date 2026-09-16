use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table, Value};

use crate::{
    AccelProfile, AccelSpeed, ClickMethod, InputRule, InputSelector, InputSettings, ScrollButton,
    ScrollFactor, ScrollMethod, TapButtonMap,
    binding::pointer::{button_code, button_names},
    lua::{Candidate, boolean_value, for_each_field, number_value, schema_error, string_value},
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
    let settings = parse_settings(table)?;
    if selector == Some(InputSelector::Mouse)
        && let Some(field) = settings.touchpad_only_field()
    {
        return Err(schema_error(format!(
            "input.{field} cannot apply to the `mouse` selector, which never matches a touchpad"
        )));
    }
    Ok((selector, settings))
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
    for_each_field(table, "input", |key, value| {
        let field = format!("input.{key}");
        match key.as_str() {
            "enabled" => settings.set_enabled(boolean_value(value, &field)?),
            "tap" => settings.set_tap(boolean_value(value, &field)?),
            "tap_drag" => settings.set_tap_drag(boolean_value(value, &field)?),
            "tap_drag_lock" => settings.set_tap_drag_lock(boolean_value(value, &field)?),
            "tap_button_map" => {
                settings.set_tap_button_map(named(value, &field, &TapButtonMap::NAMES)?);
            }
            "natural_scroll" => settings.set_natural_scroll(boolean_value(value, &field)?),
            "left_handed" => settings.set_left_handed(boolean_value(value, &field)?),
            "middle_emulation" => settings.set_middle_emulation(boolean_value(value, &field)?),
            "disable_while_typing" => {
                settings.set_disable_while_typing(boolean_value(value, &field)?);
            }
            "disable_while_trackpointing" => {
                settings.set_disable_while_trackpointing(boolean_value(value, &field)?);
            }
            "accel_speed" => {
                let speed = AccelSpeed::new(number_value(value, &field)?).ok_or_else(|| {
                    schema_error("input.accel_speed must be finite and between -1.0 and 1.0")
                })?;
                settings.set_accel_speed(speed);
            }
            "accel_profile" => settings.set_accel_profile(named(
                value,
                &field,
                &[
                    ("adaptive", AccelProfile::Adaptive),
                    ("flat", AccelProfile::Flat),
                ],
            )?),
            "click_method" => {
                settings.set_click_method(named(value, &field, &ClickMethod::NAMES)?);
            }
            "scroll_method" => {
                settings.set_scroll_method(named(value, &field, &ScrollMethod::NAMES)?);
            }
            "scroll_button" => {
                let name = string_value(value, &field)?;
                let code = button_code(&name).ok_or_else(|| {
                    schema_error(format!(
                        "input.scroll_button must be one of {}, got `{name}`",
                        button_names()
                    ))
                })?;
                settings.set_scroll_button(ScrollButton::new(code));
            }
            "scroll_button_lock" => settings.set_scroll_button_lock(boolean_value(value, &field)?),
            "scroll_factor" => {
                let factor = ScrollFactor::new(number_value(value, &field)?).ok_or_else(|| {
                    schema_error(format!(
                        "input.scroll_factor must be finite and between {} and {}",
                        ScrollFactor::MIN,
                        ScrollFactor::MAX
                    ))
                })?;
                settings.set_scroll_factor(factor);
            }
            _ => return Err(schema_error(format!("unknown input field `{key}`"))),
        }
        Ok(())
    })?;
    Ok(settings)
}

/// resolves a string field against its accepted names
fn named<T: Copy>(value: Value, field: &str, names: &[(&str, T)]) -> mlua::Result<T> {
    let value = string_value(value, field)?;
    names
        .iter()
        .find(|(name, _)| *name == value)
        .map(|(_, parsed)| *parsed)
        .ok_or_else(|| {
            let expected = names
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>()
                .join(", ");
            schema_error(format!("{field} must be one of {expected}, got `{value}`"))
        })
}
