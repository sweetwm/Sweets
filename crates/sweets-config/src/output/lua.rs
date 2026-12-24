use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table, Value};

use crate::{
    AdaptiveSyncMode, Direction, LayoutKind, MonitorAlignment, MonitorDescription, MonitorMode,
    MonitorModeRequest, MonitorPosition, MonitorRule, MonitorScale, MonitorScaleRequest,
    MonitorSelector, MonitorTransform, RgbRange, SdrBrightness, StyleOverride,
    WorkspaceLayoutOverride, WorkspaceRule,
    edges::edges_value,
    lua::{
        Candidate, boolean_value, integer_value, master_count_value, master_percent_value,
        master_position_value, schema_error, string_value, strip_direction_value,
    },
    output::FRACTIONAL_SCALE_DENOMINATOR,
    scrolling::lua::parse_override,
    style::lua::parse_section,
};

const MODE_DIMENSION_MAX: i32 = 16_384;
const REFRESH_HZ_MIN: f64 = 1.0;
const REFRESH_HZ_MAX: f64 = 1_000.0;
const SCALE_MIN: f64 = 0.1;
const SCALE_MAX: f64 = 16.0;

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    let monitors = Rc::clone(&candidate);
    sweets.set(
        "monitor",
        lua.create_function(move |lua, arguments: MultiValue| {
            let rule = parse_monitor(arguments)?;
            let mut candidate = monitors.borrow_mut();
            let origin = candidate.origin(lua);
            candidate
                .output_builder_mut()
                .push_monitor(rule, origin)
                .map_err(schema_error)
        })?,
    )?;

    sweets.set(
        "workspace",
        lua.create_function(move |_, arguments: MultiValue| {
            let rule = parse_workspace(arguments)?;
            candidate
                .borrow_mut()
                .output_builder_mut()
                .push_workspace(rule)
                .map_err(schema_error)
        })?,
    )
}

fn parse_monitor(mut arguments: MultiValue) -> mlua::Result<MonitorRule> {
    if arguments.len() != 2 {
        return Err(schema_error(
            "sweets.monitor expects exactly a name and rule table",
        ));
    }
    let selector = match arguments
        .pop_front()
        .ok_or_else(|| schema_error("sweets.monitor requires a name"))?
    {
        Value::String(name) if name.to_str()?.as_ref() == "*" => MonitorSelector::Fallback,
        value => parse_selector(value)?,
    };
    let table = table_value(
        arguments
            .pop_front()
            .ok_or_else(|| schema_error("sweets.monitor requires a rule table"))?,
        "monitor rule",
    )?;
    let mut position = None;
    let mut mode = None;
    let mut refresh_millihertz = None;
    let mut scale = None;
    let mut transform = None;
    let mut enabled = None;
    let mut adaptive_sync = None;
    let mut allow_tearing = None;
    let mut max_render_time = None;
    let mut rgb_range = None;
    let mut hdr = None;
    let mut sdr_brightness = None;
    let mut background = None;
    let mut focus_at_startup = false;
    let mut style = StyleOverride::default();
    let mut struts = None;
    let mut scrolling = crate::ScrollingOverride::default();
    for_each_string_field(table, "monitor", |key, value| {
        if matches!(selector, MonitorSelector::Fallback)
            && matches!(key.as_str(), "position" | "enabled" | "focus_at_startup")
        {
            return Err(schema_error(format!(
                "fallback monitor rule may not set `{key}`"
            )));
        }
        match key.as_str() {
            "position" => {
                position = Some(parse_position(value)?);
                Ok(())
            }
            "mode" => {
                mode = Some(parse_mode(value)?);
                Ok(())
            }
            "refresh_hz" => {
                refresh_millihertz = Some(parse_refresh(value)?);
                Ok(())
            }
            "scale" => {
                scale = Some(parse_scale(value)?);
                Ok(())
            }
            "transform" => {
                transform = Some(parse_transform(value)?);
                Ok(())
            }
            "enabled" => {
                enabled = Some(boolean_value(value, "monitor enabled")?);
                Ok(())
            }
            "adaptive_sync" => {
                adaptive_sync = Some(parse_adaptive_sync(value)?);
                Ok(())
            }
            "allow_tearing" => {
                allow_tearing = Some(boolean_value(value, "monitor allow_tearing")?);
                Ok(())
            }
            "max_render_time" => {
                let milliseconds = integer_value(value, "monitor max_render_time", 1, 1000)?;
                max_render_time = crate::MaxRenderTime::new(milliseconds as u16);
                Ok(())
            }
            "rgb_range" => {
                rgb_range = Some(parse_rgb_range(value)?);
                Ok(())
            }
            "hdr" => {
                hdr = Some(boolean_value(value, "monitor hdr")?);
                Ok(())
            }
            "sdr_brightness" => {
                sdr_brightness = Some(parse_sdr_brightness(value)?);
                Ok(())
            }
            "background" => {
                background = Some(crate::background::lua::parse(value, "monitor.background")?);
                Ok(())
            }
            "focus_at_startup" => {
                focus_at_startup = boolean_value(value, "monitor focus_at_startup")?;
                Ok(())
            }
            "struts" => {
                struts = Some(edges_value(value, "monitor.struts")?);
                Ok(())
            }
            "scrolling" => {
                scrolling = parse_override(
                    table_value(value, "monitor.scrolling")?,
                    "monitor.scrolling",
                )?;
                Ok(())
            }
            _ => parse_section(&key, value, &mut style, "monitor")
                .unwrap_or_else(|| Err(schema_error(format!("unknown monitor field `{key}`")))),
        }
    })?;
    MonitorRule::with_selector(
        selector,
        position,
        mode,
        refresh_millihertz,
        scale,
        transform,
        enabled,
    )
    .map(|rule| {
        rule.with_max_render_time(max_render_time)
            .with_adaptive_sync(adaptive_sync)
            .with_allow_tearing(allow_tearing)
            .with_rgb_range(rgb_range)
            .with_hdr(hdr)
            .with_sdr_brightness(sdr_brightness)
            .with_presentation(background, focus_at_startup)
            .with_layout(style, struts, scrolling)
    })
    .ok_or_else(|| schema_error("monitor rule is outside supported bounds"))
}

/// a bare string names a connector, a table names the monitor's own identity
pub(crate) fn parse_selector(value: Value) -> mlua::Result<MonitorSelector> {
    let Value::Table(table) = value else {
        let name = string_value(value, "monitor name")?;
        if name.is_empty() {
            return Err(schema_error("monitor name must not be empty"));
        }
        return Ok(MonitorSelector::Connector(name));
    };
    let mut make = None;
    let mut model = None;
    let mut serial = None;
    for_each_string_field(table, "monitor description", |key, value| {
        match key.as_str() {
            "make" => {
                make = Some(string_value(value, "monitor make")?);
                Ok(())
            }
            "model" => {
                model = Some(string_value(value, "monitor model")?);
                Ok(())
            }
            "serial" => {
                serial = Some(string_value(value, "monitor serial")?);
                Ok(())
            }
            _ => Err(schema_error(format!(
                "unknown monitor description field `{key}`"
            ))),
        }
    })?;
    MonitorDescription::new(make, model, serial)
        .map(MonitorSelector::Description)
        .ok_or_else(|| {
            schema_error("monitor description requires a non-empty make, model, or serial")
        })
}

fn parse_rgb_range(value: Value) -> mlua::Result<RgbRange> {
    match string_value(value, "monitor rgb_range")?.as_str() {
        "auto" => Ok(RgbRange::Auto),
        "full" => Ok(RgbRange::Full),
        "limited" => Ok(RgbRange::Limited),
        _ => Err(schema_error(
            "monitor rgb_range must be auto, full, or limited",
        )),
    }
}

fn parse_sdr_brightness(value: Value) -> mlua::Result<SdrBrightness> {
    let nits = integer_value(
        value,
        "monitor sdr_brightness",
        i32::from(SdrBrightness::MIN),
        i32::from(SdrBrightness::MAX),
    )?;
    u16::try_from(nits)
        .ok()
        .and_then(SdrBrightness::new)
        .ok_or_else(|| schema_error("monitor sdr_brightness is outside supported bounds"))
}

fn parse_adaptive_sync(value: Value) -> mlua::Result<AdaptiveSyncMode> {
    match value {
        Value::Boolean(false) => Ok(AdaptiveSyncMode::Disabled),
        Value::Boolean(true) => Ok(AdaptiveSyncMode::Always),
        value => match string_value(value, "monitor adaptive_sync")?.as_str() {
            "disabled" => Ok(AdaptiveSyncMode::Disabled),
            "always" => Ok(AdaptiveSyncMode::Always),
            "on_demand" => Ok(AdaptiveSyncMode::OnDemand),
            _ => Err(schema_error(
                "monitor adaptive_sync must be false, true, disabled, always, or on_demand",
            )),
        },
    }
}

pub(crate) fn parse_monitor_preferences(value: Value) -> mlua::Result<Vec<MonitorSelector>> {
    let Value::Table(table) = value else {
        return parse_selector(value).map(|selector| vec![selector]);
    };
    let mut entries = 0;
    let mut description = false;
    for pair in table.clone().pairs::<Value, Value>() {
        let (key, _) = pair?;
        match key {
            Value::String(_) => description = true,
            Value::Integer(index) if (1..=8).contains(&index) => entries += 1,
            _ => {
                return Err(schema_error(
                    "monitor list must contain 1 to 8 consecutive choices",
                ));
            }
        }
    }
    if description {
        if entries != 0 {
            return Err(schema_error(
                "monitor cannot mix a description and a preference list",
            ));
        }
        return parse_selector(Value::Table(table)).map(|selector| vec![selector]);
    }
    if entries == 0 {
        return Err(schema_error("monitor list must contain 1 to 8 choices"));
    }
    let mut selectors = Vec::with_capacity(entries);
    for index in 1..=entries {
        let value = table.raw_get::<Value>(index)?;
        if value.is_nil() {
            return Err(schema_error(
                "monitor list must contain consecutive choices",
            ));
        }
        let selector = parse_selector(value)?;
        if selectors.contains(&selector) {
            return Err(schema_error("monitor list contains a duplicate selector"));
        }
        selectors.push(selector);
    }
    Ok(selectors)
}

fn parse_workspace(mut arguments: MultiValue) -> mlua::Result<WorkspaceRule> {
    if arguments.len() != 2 {
        return Err(schema_error(
            "sweets.workspace expects exactly a number and rule table",
        ));
    }
    let number = integer_value(
        arguments
            .pop_front()
            .ok_or_else(|| schema_error("sweets.workspace requires a number"))?,
        "workspace number",
        1,
        10,
    )? as u8;
    let table = table_value(
        arguments
            .pop_front()
            .ok_or_else(|| schema_error("sweets.workspace requires a rule table"))?,
        "workspace rule",
    )?;
    let mut name = None;
    let mut monitors = Vec::new();
    let mut layout = WorkspaceLayoutOverride::default();
    let mut open_as_floating = None;
    let mut style = StyleOverride::default();
    for_each_string_field(table, "workspace", |key, value| match key.as_str() {
        "name" => {
            let label = string_value(value, "workspace name")?;
            if label.trim().is_empty()
                || label.chars().count() > 32
                || label.chars().any(char::is_control)
            {
                return Err(schema_error(format!(
                    "workspace {number} name must contain 1 to 32 printable characters"
                )));
            }
            name = Some(label);
            Ok(())
        }
        "monitor" => {
            monitors = parse_monitor_preferences(value)
                .map_err(|error| schema_error(format!("workspace {number} monitor: {error}")))?;
            Ok(())
        }
        "layout" => {
            let name = string_value(value, "workspace layout")?;
            layout.layout = Some(LayoutKind::parse(&name).ok_or_else(|| {
                schema_error(format!("unknown layout `{name}` in sweets.workspace"))
            })?);
            Ok(())
        }
        "master" => {
            layout.master_percent = Some(master_percent_value(value, "workspace.master")?);
            Ok(())
        }
        "master_count" => {
            layout.master_count = Some(master_count_value(value, "workspace.master_count")?);
            Ok(())
        }
        "master_position" => {
            layout.master_position =
                Some(master_position_value(value, "workspace.master_position")?);
            Ok(())
        }
        "direction" => {
            layout.direction = Some(strip_direction_value(value, "workspace.direction")?);
            Ok(())
        }
        "open_as_floating" => {
            open_as_floating = Some(boolean_value(value, "workspace open_as_floating")?);
            Ok(())
        }
        "scrolling" => {
            layout.scrolling = parse_override(
                table_value(value, "workspace.scrolling")?,
                "workspace.scrolling",
            )?;
            Ok(())
        }
        _ => parse_section(&key, value, &mut style, "workspace")
            .unwrap_or_else(|| Err(schema_error(format!("unknown workspace field `{key}`")))),
    })?;
    Ok(WorkspaceRule::new(
        number,
        name,
        monitors,
        layout,
        open_as_floating,
        style,
    ))
}

fn parse_position(value: Value) -> mlua::Result<MonitorPosition> {
    let table = table_value(value, "monitor position")?;
    if table.raw_len() == 0 {
        return parse_relative_position(table);
    }
    validate_pair_shape(&table, "monitor position")?;
    let x = integer_value(
        table.raw_get::<Value>(1)?,
        "monitor position x",
        i32::MIN,
        i32::MAX,
    )?;
    let y = integer_value(
        table.raw_get::<Value>(2)?,
        "monitor position y",
        i32::MIN,
        i32::MAX,
    )?;
    Ok(MonitorPosition::Absolute((x, y)))
}

fn parse_relative_position(table: Table) -> mlua::Result<MonitorPosition> {
    let mut placement = None;
    let mut align = MonitorAlignment::default();
    for_each_string_field(table, "monitor position", |key, value| {
        let direction = match key.as_str() {
            "left_of" => Direction::Left,
            "right_of" => Direction::Right,
            "above" => Direction::Up,
            "below" => Direction::Down,
            "align" => {
                align = match string_value(value, "monitor position align")?.as_str() {
                    "start" => MonitorAlignment::Start,
                    "center" => MonitorAlignment::Center,
                    "end" => MonitorAlignment::End,
                    _ => {
                        return Err(schema_error(
                            "monitor position align must be start, center, or end",
                        ));
                    }
                };
                return Ok(());
            }
            _ => {
                return Err(schema_error(format!(
                    "unknown monitor position field `{key}`"
                )));
            }
        };
        if placement.is_some() {
            return Err(schema_error(
                "monitor position requires exactly one direction",
            ));
        }
        let anchor = parse_selector(value)?;
        if anchor.connector() == Some("*") {
            return Err(schema_error(
                "monitor position cannot reference the fallback rule",
            ));
        }
        placement = Some((direction, anchor));
        Ok(())
    })?;
    let (direction, anchor) =
        placement.ok_or_else(|| schema_error("monitor position requires exactly one direction"))?;
    Ok(MonitorPosition::Relative {
        anchor,
        direction,
        align,
    })
}

fn validate_pair_shape(table: &Table, field: &str) -> mlua::Result<()> {
    if table.raw_len() != 2 {
        return Err(schema_error(format!(
            "{field} must contain exactly two integers"
        )));
    }
    let mut fields = 0;
    table.for_each::<Value, Value>(|key, _| {
        fields += 1;
        let Value::Integer(index) = key else {
            return Err(schema_error(format!(
                "{field} keys must be consecutive integers"
            )));
        };
        if !(1..=2).contains(&index) {
            return Err(schema_error(format!(
                "{field} keys must be consecutive integers"
            )));
        }
        Ok(())
    })?;
    if fields != 2 {
        return Err(schema_error(format!("{field} must not contain holes")));
    }
    Ok(())
}

fn parse_mode(value: Value) -> mlua::Result<MonitorModeRequest> {
    if !matches!(value, Value::Table(_)) {
        return match string_value(value, "monitor mode")?.as_str() {
            "preferred" => Ok(MonitorModeRequest::Preferred),
            "highest" => Ok(MonitorModeRequest::Highest),
            "highest_refresh" => Ok(MonitorModeRequest::HighestRefresh),
            _ => Err(schema_error(
                "monitor mode must be { width, height }, preferred, highest, or highest_refresh",
            )),
        };
    }
    let table = table_value(value, "monitor mode")?;
    validate_pair_shape(&table, "monitor mode")?;
    let width = integer_value(
        table.raw_get::<Value>(1)?,
        "monitor mode width",
        1,
        MODE_DIMENSION_MAX,
    )?;
    let height = integer_value(
        table.raw_get::<Value>(2)?,
        "monitor mode height",
        1,
        MODE_DIMENSION_MAX,
    )?;
    MonitorMode::new(width as u16, height as u16)
        .map(MonitorModeRequest::Exact)
        .ok_or_else(|| schema_error("monitor mode is outside supported bounds"))
}

fn parse_refresh(value: Value) -> mlua::Result<i32> {
    let hz = match value {
        Value::Integer(value) => value as f64,
        Value::Number(value) => value,
        value => {
            return Err(schema_error(format!(
                "monitor refresh_hz must be a number, got {}",
                value.type_name()
            )));
        }
    };
    if !hz.is_finite() || !(REFRESH_HZ_MIN..=REFRESH_HZ_MAX).contains(&hz) {
        return Err(schema_error(format!(
            "monitor refresh_hz must be finite and between {REFRESH_HZ_MIN} and {REFRESH_HZ_MAX}"
        )));
    }
    Ok((hz * 1_000.0).round() as i32)
}

fn parse_scale(value: Value) -> mlua::Result<MonitorScaleRequest> {
    let scale = match value {
        Value::Integer(value) => value as f64,
        Value::Number(value) => value,
        Value::String(_) => {
            return match string_value(value, "monitor scale")?.as_str() {
                "auto" => Ok(MonitorScaleRequest::Auto),
                _ => Err(schema_error("monitor scale must be a number or auto")),
            };
        }
        value => {
            return Err(schema_error(format!(
                "monitor scale must be a number or auto, got {}",
                value.type_name()
            )));
        }
    };
    if !scale.is_finite() || !(SCALE_MIN..=SCALE_MAX).contains(&scale) {
        return Err(schema_error(format!(
            "monitor scale must be finite and between {SCALE_MIN} and {SCALE_MAX}"
        )));
    }
    let units = (scale * f64::from(FRACTIONAL_SCALE_DENOMINATOR)).round();
    let represented = units / f64::from(FRACTIONAL_SCALE_DENOMINATOR);
    if (represented - scale).abs() > 1e-9 {
        return Err(schema_error(
            "monitor scale must be representable in increments of 1/120",
        ));
    }
    MonitorScale::from_units(units as u16)
        .map(MonitorScaleRequest::Fixed)
        .ok_or_else(|| schema_error("monitor scale is outside supported bounds"))
}

fn parse_transform(value: Value) -> mlua::Result<MonitorTransform> {
    let value = string_value(value, "monitor transform")?;
    match value.as_str() {
        "normal" => Ok(MonitorTransform::Normal),
        "90" => Ok(MonitorTransform::Rotate90),
        "180" => Ok(MonitorTransform::Rotate180),
        "270" => Ok(MonitorTransform::Rotate270),
        "flipped" => Ok(MonitorTransform::Flipped),
        "flipped-90" => Ok(MonitorTransform::Flipped90),
        "flipped-180" => Ok(MonitorTransform::Flipped180),
        "flipped-270" => Ok(MonitorTransform::Flipped270),
        _ => Err(schema_error(format!("unknown monitor transform `{value}`"))),
    }
}

fn table_value(value: Value, field: &str) -> mlua::Result<Table> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{field} must be a table, got {}",
            value.type_name()
        )));
    };
    Ok(table)
}

fn for_each_string_field(
    table: Table,
    section: &str,
    mut visit: impl FnMut(String, Value) -> mlua::Result<()>,
) -> mlua::Result<()> {
    let mut fields = 0;
    table.for_each::<Value, Value>(|key, value| {
        fields += 1;
        if fields > 32 {
            return Err(schema_error(format!(
                "{section} exceeds the 32-field limit"
            )));
        }
        let key = string_value(key, &format!("{section} field name"))?;
        visit(key, value)
    })
}
