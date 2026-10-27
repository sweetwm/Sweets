use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use super::{
    ColumnWidth, ColumnWidthPresets, NarrowStrip, ScrollingConfig, ScrollingFocus, SingleColumn,
    StripDirection,
};
use crate::lua::{
    Candidate, boolean_value, for_each_field, number_value, schema_error, string_value,
};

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

/// one column width, as the scrolling policy and window rules both write it
pub(crate) fn column_width_value(value: Value, field: &str) -> mlua::Result<ColumnWidth> {
    let number = number_value(value, field)?;
    ColumnWidth::from_number(number).ok_or_else(|| {
        schema_error(format!(
            "{field} must be a share from 0.05 through 1, or a whole number of logical pixels up to {}",
            ColumnWidth::FIXED_MAX
        ))
    })
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "scrolling", |key, value| match key.as_str() {
        "column_width" => {
            let width = column_width_value(value, "scrolling.column_width")?;
            config.scrolling_mut().set_column_width(width);
            Ok(())
        }
        "column_widths" => {
            let presets = presets_value(value, "scrolling.column_widths")?;
            config.scrolling_mut().set_column_widths(presets);
            Ok(())
        }
        "member_sizes" => {
            let presets = presets_value(value, "scrolling.member_sizes")?;
            config.scrolling_mut().set_member_sizes(presets);
            Ok(())
        }
        "resize_step" => {
            let number = number_value(value, "scrolling.resize_step")?;
            let basis = (number * f64::from(ColumnWidth::PROPORTION_DENOMINATOR)).round();
            let range = f64::from(ScrollingConfig::RESIZE_STEP_MIN)
                ..=f64::from(ScrollingConfig::RESIZE_STEP_MAX);
            if !number.is_finite() || !range.contains(&basis) {
                return Err(schema_error(
                    "scrolling.resize_step must be a share from 0.01 through 0.5",
                ));
            }
            config.scrolling_mut().set_resize_step(basis as u16);
            Ok(())
        }
        "focus" => {
            let text = string_value(value, "scrolling.focus")?;
            let focus = ScrollingFocus::parse(&text).ok_or_else(|| {
                schema_error("scrolling.focus must be fit, center, or center_on_overflow")
            })?;
            config.scrolling_mut().set_focus(focus);
            Ok(())
        }
        "follow_min_visible" => {
            let number = number_value(value, "scrolling.follow_min_visible")?;
            let basis = (number * f64::from(ColumnWidth::PROPORTION_DENOMINATOR)).round();
            if !number.is_finite()
                || !(0.0..=f64::from(ColumnWidth::PROPORTION_DENOMINATOR)).contains(&basis)
            {
                return Err(schema_error(
                    "scrolling.follow_min_visible must be a share from 0 through 1",
                ));
            }
            config.scrolling_mut().set_follow_min_visible(basis as u16);
            Ok(())
        }
        "drag_edge_scroll" => {
            let enabled = boolean_value(value, "scrolling.drag_edge_scroll")?;
            config.scrolling_mut().set_drag_edge_scroll(enabled);
            Ok(())
        }
        "wrap_focus" => {
            let wrap = boolean_value(value, "scrolling.wrap_focus")?;
            config.scrolling_mut().set_wrap_focus(wrap);
            Ok(())
        }
        "direction" => {
            let text = string_value(value, "scrolling.direction")?;
            let direction = StripDirection::parse(&text).ok_or_else(|| {
                schema_error("scrolling.direction must be right, left, down, or up")
            })?;
            let policy = config.scrolling().with_direction(direction);
            *config.scrolling_mut() = policy;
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

fn presets_value(value: Value, field: &str) -> mlua::Result<ColumnWidthPresets> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{field} must be an array of lengths, got {}",
            value.type_name()
        )));
    };
    let mut entries = [None; ColumnWidthPresets::MAX];
    let mut count = 0usize;
    table.for_each::<Value, Value>(|key, value| {
        let Value::Integer(index) = key else {
            return Err(schema_error(format!("{field} must be an array of lengths")));
        };
        let index = usize::try_from(index)
            .ok()
            .and_then(|index| index.checked_sub(1))
            .filter(|index| *index < entries.len())
            .ok_or_else(|| {
                schema_error(format!(
                    "{field} may contain at most {} lengths",
                    ColumnWidthPresets::MAX
                ))
            })?;
        let width = column_width_value(value, field)?;
        if entries.contains(&Some(width)) {
            return Err(schema_error(format!("{field} must not repeat a length")));
        }
        entries[index] = Some(width);
        count += 1;
        Ok(())
    })?;
    let widths = entries
        .into_iter()
        .take(count)
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| schema_error(format!("{field} must be a contiguous array starting at 1")))?;
    ColumnWidthPresets::new(&widths)
        .ok_or_else(|| schema_error(format!("{field} must list at least one length")))
}
