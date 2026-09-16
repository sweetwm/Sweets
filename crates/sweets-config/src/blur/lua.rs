use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table};

use crate::{
    BlurMode, BlurNoise, BlurStrength,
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
        "blur",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.blur_seen {
                return Err(schema_error("sweets.blur may be declared only once"));
            }
            candidate.blur_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    let mut next = config.blur();
    for_each_field(table, "blur", |key, value| match key.as_str() {
        "enabled" => {
            next.set_enabled(boolean_value(value, "blur.enabled")?);
            Ok(())
        }
        "mode" => {
            let value = string_value(value, "blur.mode")?;
            let mode = BlurMode::parse(&value)
                .ok_or_else(|| schema_error("blur.mode must be optimized or scene"))?;
            next.set_mode(mode);
            Ok(())
        }
        "strength" => {
            let value = integer_value(
                value,
                "blur.strength",
                i32::from(BlurStrength::MIN),
                i32::from(BlurStrength::MAX),
            )? as u8;
            let strength = BlurStrength::new(value)
                .ok_or_else(|| schema_error("blur.strength must be between 1 and 15"))?;
            next.set_strength(strength);
            Ok(())
        }
        "noise" => {
            let value = number_value(value, "blur.noise")?;
            let noise = BlurNoise::new(value).ok_or_else(|| {
                schema_error("blur.noise must be finite and between 0.0 and 0.25")
            })?;
            next.finish_mut().set_noise(noise);
            Ok(())
        }
        "saturation" => {
            let value = number_value(value, "blur.saturation")?;
            next.finish_mut().set_saturation(value).ok_or_else(|| {
                schema_error("blur.saturation must be finite and between 0.0 and 4.0")
            })
        }
        "brightness" => {
            let value = number_value(value, "blur.brightness")?;
            next.finish_mut().set_brightness(value).ok_or_else(|| {
                schema_error("blur.brightness must be finite and between 0.0 and 2.0")
            })
        }
        "contrast" => {
            let value = number_value(value, "blur.contrast")?;
            next.finish_mut()
                .set_contrast(value)
                .ok_or_else(|| schema_error("blur.contrast must be finite and between 0.0 and 2.0"))
        }
        _ => Err(schema_error(format!("unknown blur field `{key}`"))),
    })?;
    *config.blur_mut() = next;
    Ok(())
}
