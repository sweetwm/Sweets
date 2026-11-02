use mlua::{Table, Value};

use super::{Background, BackgroundBase, BackgroundBlob, BackgroundRadial};
use crate::{
    Rgba,
    lua::{for_each_field, integer_value, parse_color, schema_error, string_value},
};

pub(crate) fn parse(value: Value, field: &str) -> mlua::Result<Background> {
    let Value::Table(table) = value else {
        return Ok(Background::solid(color(value, field)?));
    };
    let mode = string_value(table.raw_get("mode")?, &format!("{field}.mode"))?;
    if mode != "layered" {
        return Ok(Background {
            base: base(table, field, &mode)?,
            blobs: Default::default(),
        });
    }
    fields(&table, field, &["mode", "base", "blobs"])?;
    let base_field = format!("{field}.base");
    let base = parse_base(table.raw_get("base")?, &base_field)?;
    let Value::Table(list) = table.raw_get("blobs")? else {
        return Err(schema_error(format!(
            "{field}.blobs must be a dense list of at most {} blobs",
            Background::MAX_BLOBS
        )));
    };
    let mut blobs = Vec::new();
    let mut count = 0;
    for pair in list.clone().pairs::<Value, Value>() {
        let (key, _) = pair?;
        count += 1;
        if count > Background::MAX_BLOBS
            || !matches!(key, Value::Integer(i) if (1..=Background::MAX_BLOBS as i64).contains(&i))
        {
            return Err(schema_error(format!(
                "{field}.blobs must be a dense list of at most {} blobs",
                Background::MAX_BLOBS
            )));
        }
    }
    for index in 1..=count {
        let path = format!("{field}.blobs[{index}]");
        let Value::Table(blob) = list.raw_get(index)? else {
            return Err(schema_error(format!(
                "{path} must be a blob table; holes are not allowed"
            )));
        };
        fields(&blob, &path, &["color", "opacity", "x", "y", "radius"])?;
        blobs.push(BackgroundBlob {
            color: color(blob.raw_get("color")?, &format!("{path}.color"))?,
            opacity: percent(&blob, "opacity", &path, 100, 0, 100)? as u8,
            x: percent(&blob, "x", &path, 50, 0, 100)? as u8,
            y: percent(&blob, "y", &path, 50, 0, 100)? as u8,
            radius: percent(&blob, "radius", &path, 100, 1, 400)?,
        });
    }
    Ok(Background {
        base,
        blobs: blobs.into(),
    })
}

fn parse_base(value: Value, field: &str) -> mlua::Result<BackgroundBase> {
    let Value::Table(table) = value else {
        return Ok(BackgroundBase::Solid(opaque_color(value, field)?));
    };
    let mode = string_value(table.raw_get("mode")?, &format!("{field}.mode"))?;
    let base = base(table, field, &mode)?;
    if let BackgroundBase::Solid(color) = base {
        opaque(color, field)?;
    }
    Ok(base)
}

fn base(table: Table, field: &str, mode: &str) -> mlua::Result<BackgroundBase> {
    match mode {
        "solid" => {
            fields(&table, field, &["mode", "color"])?;
            Ok(BackgroundBase::Solid(color(
                table.raw_get("color")?,
                &format!("{field}.color"),
            )?))
        }
        "gradient" => {
            let corners = ["top_left", "top_right", "bottom_left", "bottom_right"];
            fields(
                &table,
                field,
                &[
                    "mode",
                    "top_left",
                    "top_right",
                    "bottom_left",
                    "bottom_right",
                ],
            )?;
            let mut colors = [Rgba::new(0, 0, 0, 255); 4];
            for (color, corner) in colors.iter_mut().zip(corners) {
                *color = opaque_color(table.raw_get(corner)?, &format!("{field}.{corner}"))?;
            }
            Ok(BackgroundBase::Gradient(colors))
        }
        "radial" => {
            fields(
                &table,
                field,
                &["mode", "center", "edge", "center_x", "center_y", "radius"],
            )?;
            Ok(BackgroundBase::Radial(BackgroundRadial {
                center: opaque_color(table.raw_get("center")?, &format!("{field}.center"))?,
                edge: opaque_color(table.raw_get("edge")?, &format!("{field}.edge"))?,
                x: percent(&table, "center_x", field, 50, 0, 100)? as u8,
                y: percent(&table, "center_y", field, 50, 0, 100)? as u8,
                radius: percent(&table, "radius", field, 100, 1, 400)?,
            }))
        }
        _ => Err(schema_error(format!(
            "{field}.mode must be solid, gradient or radial{}",
            if field.ends_with(".base") {
                ""
            } else {
                ", or layered"
            }
        ))),
    }
}

fn fields(table: &Table, field: &str, allowed: &[&str]) -> mlua::Result<()> {
    for_each_field(table.clone(), field, |key, _| {
        if allowed.contains(&key.as_str()) {
            Ok(())
        } else {
            Err(schema_error(format!("unknown {field} field `{key}`")))
        }
    })
}

fn percent(
    table: &Table,
    key: &str,
    field: &str,
    default: i32,
    min: i32,
    max: i32,
) -> mlua::Result<u16> {
    let value = table.raw_get(key)?;
    Ok(if value == Value::Nil {
        default
    } else {
        integer_value(value, &format!("{field}.{key}"), min, max)?
    } as u16)
}

fn color(value: Value, field: &str) -> mlua::Result<Rgba> {
    let value = string_value(value, field)?;
    parse_color(&value).ok_or_else(|| schema_error(format!("{field} must be #RRGGBB or #RRGGBBAA")))
}

fn opaque_color(value: Value, field: &str) -> mlua::Result<Rgba> {
    let color = color(value, field)?;
    opaque(color, field)?;
    Ok(color)
}

fn opaque(color: Rgba, field: &str) -> mlua::Result<()> {
    if color.channels()[3] == 255 {
        Ok(())
    } else {
        Err(schema_error(format!(
            "{field} must be opaque; use alpha in layered blobs"
        )))
    }
}
