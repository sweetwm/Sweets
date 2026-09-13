use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table};

use super::{ColumnWidth, NarrowStrip, SingleColumn};
use crate::lua::{Candidate, for_each_field, number_value, schema_error, string_value};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "scrolling",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.scrolling_seen {
                return Err(schema_error("sweets.scrolling may be declared only once"));
            }
            candidate.scrolling_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "scrolling", |key, value| match key.as_str() {
        "column_width" => {
            let number = number_value(value, "scrolling.column_width")?;
            let width = ColumnWidth::from_number(number).ok_or_else(|| {
                schema_error(format!(
                    "scrolling.column_width must be a share from 0.05 through 1, or a whole number of logical pixels up to {}",
                    ColumnWidth::FIXED_MAX
                ))
            })?;
            config.scrolling_mut().set_column_width(width);
            Ok(())
        }
        "single_column" => {
            let text = string_value(value, "scrolling.single_column")?;
            let placement = SingleColumn::parse(&text).ok_or_else(|| {
                schema_error("scrolling.single_column must be fill, center, or start")
            })?;
            config.scrolling_mut().set_single_column(placement);
            Ok(())
        }
        "narrow_strip" => {
            let text = string_value(value, "scrolling.narrow_strip")?;
            let placement = NarrowStrip::parse(&text)
                .ok_or_else(|| schema_error("scrolling.narrow_strip must be center or start"))?;
            config.scrolling_mut().set_narrow_strip(placement);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown scrolling field `{key}`"))),
    })
}
