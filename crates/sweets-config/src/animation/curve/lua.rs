//! The Lua syntax of a curve: declaring one by name, and reading a `curve`
//! field that is either a name or the control points themselves

use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    AnimationCurve,
    animation::curve::{CurveNameError, CurveRegistry},
    lua::{Candidate, number_value, schema_error, string_value},
};

/// Install `sweets.curve(NAME, { x1, y1, x2, y2 })`
pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "curve",
        lua.create_function(move |_, (name, points): (Value, Value)| {
            let mut candidate = candidate.borrow_mut();
            // Not `String`: mlua coerces a number into one, so `sweets.curve(42, ..)`
            // would silently declare a curve named `42`
            let name = string_value(name, "sweets.curve name")?;
            let curve = curve_points(points, &format!("sweets.curve(\"{name}\")"))?;
            candidate
                .curves
                .declare(&name, curve)
                .map_err(|error| declare_error(&name, error))
        })?,
    )
}

fn declare_error(name: &str, error: CurveNameError) -> mlua::Error {
    schema_error(match error {
        CurveNameError::Malformed => {
            format!("sweets.curve name `{name}` must be 1 to 64 letters, digits, `_` or `-`")
        }
        CurveNameError::Builtin => {
            format!("sweets.curve cannot redefine the built-in curve `{name}`")
        }
        CurveNameError::Duplicate => {
            format!("sweets.curve may declare `{name}` only once per configuration layer")
        }
        CurveNameError::Limit => format!(
            "sweets.curve exceeds the {}-curve limit at `{name}`",
            CurveRegistry::LIMIT
        ),
    })
}

/// A `curve` field, which is either a declared name or the control points
pub(crate) fn curve_value(
    value: Value,
    field: &str,
    curves: &CurveRegistry,
) -> mlua::Result<AnimationCurve> {
    if matches!(value, Value::String(_)) {
        let name = string_value(value, field)?;
        return curves.get(&name).ok_or_else(|| {
            schema_error(format!(
                "{field} names the undeclared curve `{name}`; declare it with \
                 sweets.curve before this point, or use one of: {}",
                curves.known_names()
            ))
        });
    }
    curve_points(value, field)
}

/// The four control points themselves, as `sweets.curve` and an inline
/// `curve = { .. }` both take them
fn curve_points(value: Value, field: &str) -> mlua::Result<AnimationCurve> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{field} must be a declared curve name or an array of four numbers, got {}",
            value.type_name()
        )));
    };
    if table.raw_len() != 4 {
        return Err(curve_shape_error(field));
    }

    let mut points = [None; 4];
    let mut fields = 0usize;
    table.for_each::<Value, Value>(|key, value| {
        fields += 1;
        let Value::Integer(index) = key else {
            return Err(curve_shape_error(field));
        };
        let slot = usize::try_from(index)
            .ok()
            .and_then(|index| index.checked_sub(1))
            .filter(|index| *index < points.len())
            .ok_or_else(|| curve_shape_error(field))?;
        if points[slot].is_some() {
            return Err(schema_error(format!(
                "{field} contains duplicate numeric entry {}",
                slot + 1
            )));
        }
        points[slot] = Some(number_value(value, &format!("{field}[{}]", slot + 1))?);
        Ok(())
    })?;
    if fields != 4 {
        return Err(curve_shape_error(field));
    }
    let [Some(x1), Some(y1), Some(x2), Some(y2)] = points else {
        return Err(curve_shape_error(field));
    };
    AnimationCurve::new(x1, y1, x2, y2).ok_or_else(|| {
        schema_error(format!(
            "{field} requires finite x1,y1,x2,y2 with x values in 0.0..=1.0 and y values in -4.0..=4.0"
        ))
    })
}

fn curve_shape_error(field: &str) -> mlua::Error {
    schema_error(format!(
        "{field} must be a contiguous array of exactly four numbers"
    ))
}
