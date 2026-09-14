use mlua::Value;

use crate::lua::{for_each_field, integer_value, schema_error};

/// logical-pixel lengths reserved on each screen edge independently
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Edges {
    top: u16,
    bottom: u16,
    left: u16,
    right: u16,
}

impl Edges {
    /// largest accepted length on one edge, in logical pixels
    pub const MAX: u16 = 4_096;

    /// the same length on all four edges
    pub const fn uniform(length: u16) -> Self {
        Self {
            top: length,
            bottom: length,
            left: length,
            right: length,
        }
    }

    /// length reserved along the top edge
    pub const fn top(self) -> u16 {
        self.top
    }

    /// length reserved along the bottom edge
    pub const fn bottom(self) -> u16 {
        self.bottom
    }

    /// length reserved along the left edge
    pub const fn left(self) -> u16 {
        self.left
    }

    /// length reserved along the right edge
    pub const fn right(self) -> u16 {
        self.right
    }
}

/// parses a number or a four-sided table into [`Edges`]
pub(crate) fn edges_value(value: Value, field: &str) -> mlua::Result<Edges> {
    if matches!(value, Value::Integer(_)) {
        let length = integer_value(value, field, 0, i32::from(Edges::MAX))?;
        return Ok(Edges::uniform(length as u16));
    }
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{field} must be an integer or a table of top/bottom/left/right, got {}",
            value.type_name()
        )));
    };
    let mut edges = Edges::default();
    for_each_field(table, field, |key, value| {
        let side = match key.as_str() {
            "top" => &mut edges.top,
            "bottom" => &mut edges.bottom,
            "left" => &mut edges.left,
            "right" => &mut edges.right,
            _ => return Err(schema_error(format!("unknown {field} field `{key}`"))),
        };
        let length = integer_value(value, &format!("{field}.{key}"), 0, i32::from(Edges::MAX))?;
        *side = length as u16;
        Ok(())
    })?;
    Ok(edges)
}
