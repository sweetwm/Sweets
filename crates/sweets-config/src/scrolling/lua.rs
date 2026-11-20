use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use super::{
    ColumnWidth, ColumnWidthPresets, NarrowStrip, ScrollingConfig, ScrollingFocus,
    ScrollingOverride, SingleColumn,
};
use crate::lua::{
    Candidate, boolean_value, for_each_field, number_value, schema_error, string_value,
    strip_direction_value,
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
    let mut overrides = ScrollingOverride::default();
    for_each_field(table, "scrolling", |key, value| match key.as_str() {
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
            let direction = strip_direction_value(value, "scrolling.direction")?;
            config.scrolling_mut().set_direction(direction);
            Ok(())
        }
        _ => parse_override_field(&mut overrides, "scrolling", &key, value),
    })?;
    let scrolling = config.scrolling_mut();
    *scrolling = overrides.apply(*scrolling);
    Ok(())
}

pub(crate) fn parse_override(table: Table, path: &str) -> mlua::Result<ScrollingOverride> {
    let mut overrides = ScrollingOverride::default();
    for_each_field(table, path, |key, value| {
        parse_override_field(&mut overrides, path, &key, value)
    })?;
    if overrides == ScrollingOverride::default() {
        return Err(schema_error(format!(
            "{path} must configure at least one field"
        )));
    }
    Ok(overrides)
}

fn parse_override_field(
    overrides: &mut ScrollingOverride,
    path: &str,
    key: &str,
    value: Value,
) -> mlua::Result<()> {
    let field = format!("{path}.{key}");
    match key {
        "column_width" => overrides.column_width = Some(column_width_value(value, &field)?),
        "column_widths" => overrides.column_widths = Some(presets_value(value, &field)?),
        "focus" => {
            let text = string_value(value, &field)?;
            overrides.focus = Some(ScrollingFocus::parse(&text).ok_or_else(|| {
                schema_error(format!(
                    "{field} must be fit, center, or center_on_overflow"
                ))
            })?);
        }
        "single_column" => {
            let text = string_value(value, &field)?;
            overrides.single_column =
                Some(SingleColumn::parse(&text).ok_or_else(|| {
                    schema_error(format!("{field} must be fill, center, or start"))
                })?);
        }
        "narrow_strip" => {
            let text = string_value(value, &field)?;
            overrides.narrow_strip = Some(
                NarrowStrip::parse(&text)
                    .ok_or_else(|| schema_error(format!("{field} must be center or start")))?,
            );
        }
        _ => return Err(schema_error(format!("unknown {path} field `{key}`"))),
    }
    Ok(())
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
