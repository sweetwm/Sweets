use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    ShadowOffset, ShadowPower, ShadowRange, ShadowScale,
    border::lua::parse_paint,
    lua::{Candidate, boolean_value, for_each_field, integer_value, number_value, schema_error},
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "shadow",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.shadow_seen {
                return Err(schema_error("sweets.shadow may be declared only once"));
            }
            candidate.shadow_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    let mut next = config.shadow();
    for_each_field(table, "shadow", |key, value| match key.as_str() {
        "enabled" => {
            next.set_enabled(boolean_value(value, "shadow.enabled")?);
            Ok(())
        }
        "floating_only" => {
            next.set_floating_only(boolean_value(value, "shadow.floating_only")?);
            Ok(())
        }
        "range" => {
            let value =
                integer_value(value, "shadow.range", 0, i32::from(ShadowRange::MAX))? as u16;
            let range = ShadowRange::new(value).ok_or_else(|| {
                schema_error(format!(
                    "shadow.range must be between 0 and {}",
                    ShadowRange::MAX
                ))
            })?;
            next.set_range(range);
            Ok(())
        }
        "offset" => {
            next.set_offset(parse_offset(value)?);
            Ok(())
        }
        "render_power" => {
            let value = integer_value(
                value,
                "shadow.render_power",
                i32::from(ShadowPower::MIN),
                i32::from(ShadowPower::MAX),
            )? as u8;
            let power = ShadowPower::new(value).ok_or_else(|| {
                schema_error(format!(
                    "shadow.render_power must be between {} and {}",
                    ShadowPower::MIN,
                    ShadowPower::MAX
                ))
            })?;
            next.set_power(power);
            Ok(())
        }
        "scale" => {
            let value = number_value(value, "shadow.scale")?;
            let scale = ShadowScale::new(value).ok_or_else(|| {
                schema_error(format!(
                    "shadow.scale must be finite and between {} and {}",
                    ShadowScale::MIN,
                    ShadowScale::MAX
                ))
            })?;
            next.set_scale(scale);
            Ok(())
        }
        "sharp" => {
            next.set_sharp(boolean_value(value, "shadow.sharp")?);
            Ok(())
        }
        "color" => {
            next.set_color(parse_paint(value, "shadow.color")?);
            Ok(())
        }
        "color_inactive" => {
            next.set_color_inactive(parse_paint(value, "shadow.color_inactive")?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown shadow field `{key}`"))),
    })?;
    *config.shadow_mut() = next;
    Ok(())
}

/// parses `{ x, y }` or `{ x = x, y = y }`, the two spellings a displacement
/// is legibly written as. Integer and string keys cannot both name one axis,
/// so accepting both stays unambiguous
fn parse_offset(value: Value) -> mlua::Result<ShadowOffset> {
    let Value::Table(table) = value else {
        return Err(schema_error(
            "shadow.offset must be a table of two numbers, `{ x, y }` or `{ x = , y = }`",
        ));
    };
    let mut axes = [None; 2];
    let limit = ShadowOffset::LIMIT;
    table.for_each::<Value, Value>(|key, value| {
        let axis = match &key {
            Value::Integer(1) => 0,
            Value::Integer(2) => 1,
            Value::String(key) if key.as_bytes().as_ref() == b"x" => 0,
            Value::String(key) if key.as_bytes().as_ref() == b"y" => 1,
            _ => {
                return Err(schema_error(
                    "shadow.offset takes exactly an x and a y displacement",
                ));
            }
        };
        let field = if axis == 0 {
            "shadow.offset.x"
        } else {
            "shadow.offset.y"
        };
        if axes[axis]
            .replace(integer_value(value, field, -limit, limit)?)
            .is_some()
        {
            return Err(schema_error(format!("{field} is named twice")));
        }
        Ok(())
    })?;
    let [Some(x), Some(y)] = axes else {
        return Err(schema_error(
            "shadow.offset takes exactly an x and a y displacement",
        ));
    };
    ShadowOffset::new(x, y).ok_or_else(|| {
        schema_error(format!(
            "shadow.offset must be between -{limit} and {limit} on each axis"
        ))
    })
}
