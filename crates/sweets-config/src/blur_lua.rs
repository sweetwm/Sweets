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
            if mode == BlurMode::Optimized {
                return Err(schema_error(
                    "blur.mode optimized is not available yet; use scene",
                ));
            }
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
            next.set_noise(noise);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown blur field `{key}`"))),
    })?;
    if next.enabled() && next.mode() == BlurMode::Optimized {
        return Err(schema_error(
            "enabled blur requires mode = \"scene\" until optimized mode is available",
        ));
    }
    *config.blur_mut() = next;
    Ok(())
}
