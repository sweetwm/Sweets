use std::sync::Arc;

use mlua::Value;

use crate::lua::{for_each_field, number_value, schema_error};

/// bounded speed function sampled at uniform device-speed intervals
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccelCurve {
    step: u64,
    points: Arc<[u64]>,
}

impl AccelCurve {
    /// maximum number of samples accepted by Sweets
    pub const MAX_POINTS: usize = 64;

    /// sample spacing in device units per millisecond
    pub fn step(&self) -> f64 {
        f64::from_bits(self.step)
    }

    /// pointer speeds at successive sample positions
    pub fn points(&self) -> impl ExactSizeIterator<Item = f64> + '_ {
        self.points.iter().copied().map(f64::from_bits)
    }
}

pub(super) fn parse(value: Value, field: &str) -> mlua::Result<AccelCurve> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!("{field} must be a table")));
    };
    let mut step = None;
    let mut points = None;
    for_each_field(table, field, |key, value| {
        match key.as_str() {
            "step" => {
                let value = number_value(value, &format!("{field}.step"))?;
                if !value.is_finite() || value <= 0.0 {
                    return Err(schema_error(format!(
                        "{field}.step must be finite and above zero"
                    )));
                }
                step = Some(value.to_bits());
            }
            "points" => points = Some(parse_points(value, &format!("{field}.points"))?),
            _ => return Err(schema_error(format!("unknown {field} field `{key}`"))),
        }
        Ok(())
    })?;
    Ok(AccelCurve {
        step: step.ok_or_else(|| schema_error(format!("{field}.step is required")))?,
        points: points.ok_or_else(|| schema_error(format!("{field}.points is required")))?,
    })
}

fn parse_points(value: Value, field: &str) -> mlua::Result<Arc<[u64]>> {
    let error = || {
        schema_error(format!(
            "{field} must be a dense list of 2 to {} finite non-negative numbers",
            AccelCurve::MAX_POINTS
        ))
    };
    let Value::Table(table) = value else {
        return Err(error());
    };
    let mut points = Vec::new();
    table.for_each::<Value, Value>(|key, value| {
        let Value::Integer(index) = key else {
            return Err(error());
        };
        let index = usize::try_from(index)
            .ok()
            .filter(|index| (1..=AccelCurve::MAX_POINTS).contains(index))
            .ok_or_else(error)?;
        let value = number_value(value, &format!("{field}[{index}]"))?;
        if !value.is_finite() || value < 0.0 {
            return Err(error());
        }
        if points.len() < index {
            points.resize(index, None);
        }
        points[index - 1] = Some(if value == 0.0 {
            0.0f64.to_bits()
        } else {
            value.to_bits()
        });
        Ok(())
    })?;
    let points = points
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .filter(|points| points.len() >= 2)
        .ok_or_else(error)?;
    Ok(points.into())
}
