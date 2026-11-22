use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    ShadowConfig, ShadowOffset, ShadowPower, ShadowRange, ShadowScale,
    border::lua::parse_paint,
    lua::{
        Candidate, SettingFields, boolean_value, for_each_field, integer_value, number_value,
        schema_error,
    },
    settings::paint_field,
};

pub(crate) const TABLE: &str = "shadow";
const ENABLED: &str = "enabled";
const RANGE: &str = "range";
const FLOATING_ONLY: &str = "floating_only";
const COLOR: &str = "color";
const COLOR_INACTIVE: &str = "color_inactive";

pub(crate) fn schema() -> serde_json::Value {
    use serde_json::json;
    let defaults = ShadowConfig::default();
    json!({"fields": {
        (ENABLED): {"type": "boolean", "default": defaults.enabled()},
        (RANGE): {"type": "integer", "min": 0, "max": ShadowRange::MAX, "default": defaults.range().value()},
        (FLOATING_ONLY): {"type": "boolean", "default": defaults.floating_only()},
        (COLOR): paint_field(Some(defaults.color())),
        (COLOR_INACTIVE): paint_field(defaults.inactive_color_override()),
    }})
}

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
    fields: SettingFields,
) -> mlua::Result<()> {
    sweets.set(
        TABLE,
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.shadow_seen {
                return Err(schema_error("sweets.shadow may be declared only once"));
            }
            candidate.shadow_seen = true;
            parse(table, &mut candidate, fields)
        })?,
    )
}

fn parse(table: Table, candidate: &mut Candidate, fields: SettingFields) -> mlua::Result<()> {
    let mut next = candidate.config.shadow();
    let layer = candidate.layer;
    let settings = &mut candidate.settings.shadow;
    for_each_field(table, TABLE, |key, value| match key.as_str() {
        ENABLED => {
            let enabled = boolean_value(value, "shadow.enabled")?;
            next.set_enabled(enabled);
            settings.enabled.assign(layer, enabled);
            Ok(())
        }
        FLOATING_ONLY => {
            let only = boolean_value(value, "shadow.floating_only")?;
            next.set_floating_only(only);
            settings.floating_only.assign(layer, only);
            Ok(())
        }
        RANGE => {
            let value =
                integer_value(value, "shadow.range", 0, i32::from(ShadowRange::MAX))? as u16;
            let range = ShadowRange::new(value).ok_or_else(|| {
                schema_error(format!(
                    "shadow.range must be between 0 and {}",
                    ShadowRange::MAX
                ))
            })?;
            next.set_range(range);
            settings.range.assign(layer, range.value());
            Ok(())
        }
        COLOR => {
            let paint = parse_paint(value, "shadow.color")?;
            next.set_color(paint);
            settings.color.assign(layer, paint);
            Ok(())
        }
        COLOR_INACTIVE => {
            let paint = parse_paint(value, "shadow.color_inactive")?;
            next.set_color_inactive(paint);
            settings.color_inactive.assign(layer, paint);
            Ok(())
        }
        _ if matches!(fields, SettingFields::Managed) => Err(schema_error(format!(
            "shadow field `{key}` is unavailable in managed settings"
        ))),
        _ => parse_appearance(&mut next, &key, value),
    })?;
    *candidate.config.shadow_mut() = next;
    Ok(())
}

fn parse_appearance(next: &mut ShadowConfig, key: &str, value: Value) -> mlua::Result<()> {
    match key {
        "offset" => {
            next.set_offset(parse_offset(value)?);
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
        }
        "sharp" => {
            next.set_sharp(boolean_value(value, "shadow.sharp")?);
        }
        _ => return Err(schema_error(format!("unknown shadow field `{key}`"))),
    }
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
