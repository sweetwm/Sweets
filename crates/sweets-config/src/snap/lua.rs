use mlua::Value;

use crate::{
    SnapConfig,
    lua::{boolean_value, for_each_field, integer_value, schema_error},
};

/// Parses the `general.snap` table into a [`SnapConfig`]
pub(crate) fn snap_value(value: Value, field: &str) -> mlua::Result<SnapConfig> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{field} must be a table, got {}",
            value.type_name()
        )));
    };
    let mut snap = SnapConfig::default();
    for_each_field(table, field, |key, value| {
        let name = format!("{field}.{key}");
        match key.as_str() {
            "enabled" => {
                snap.set_enabled(boolean_value(value, &name)?);
                Ok(())
            }
            "monitor_gap" => {
                snap.set_monitor_gap(gap_value(value, &name)?);
                Ok(())
            }
            "window_gap" => {
                snap.set_window_gap(gap_value(value, &name)?);
                Ok(())
            }
            "respect_gaps" => {
                snap.set_respect_gaps(boolean_value(value, &name)?);
                Ok(())
            }
            _ => Err(schema_error(format!("unknown {field} field `{key}`"))),
        }
    })?;
    Ok(snap)
}

fn gap_value(value: Value, field: &str) -> mlua::Result<u16> {
    integer_value(value, field, 0, i32::from(SnapConfig::GAP_MAX)).map(|gap| gap as u16)
}
