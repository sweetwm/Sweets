use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table, Value};

use crate::{
    CornerRadius, OpeningPolicy, RuleLength, RuleMatcher, RulePosition, RuleSize, ViewBackend,
    WindowAnchor, WindowConfig, WindowRule, WindowStacking,
    lua::{Candidate, boolean_value, for_each_field, integer_value, schema_error, string_value},
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "rule",
        lua.create_function(move |_, mut arguments: MultiValue| {
            if arguments.len() != 1 {
                return Err(schema_error("sweets.rule expects exactly one rule table"));
            }
            let table = table_value(
                arguments
                    .pop_front()
                    .ok_or_else(|| schema_error("sweets.rule requires a rule table"))?,
                "window rule",
            )?;
            let rule = parse_rule(table)?;
            candidate
                .borrow_mut()
                .rule_builder_mut()
                .push(rule)
                .map_err(schema_error)
        })?,
    )
}

fn parse_rule(table: Table) -> mlua::Result<WindowRule> {
    let mut backend = None;
    let mut app_id = None;
    let mut title = None;
    let mut dialog = None;
    let mut transient = None;
    let mut workspace = None;
    let mut monitor = None;
    let mut floating = None;
    let mut focus = None;
    let mut size = None;
    let mut position = None;
    let mut maximized = None;
    let mut fullscreen = None;
    let mut adaptive_sync = None;
    let mut stacking = None;
    let mut corner_radius = None;

    for_each_field(table, "window rule", |key, value| match key.as_str() {
        "backend" => {
            backend = Some(parse_backend(value)?);
            Ok(())
        }
        "app_id" => {
            app_id = Some(nonempty_string(value, "window rule app_id")?);
            Ok(())
        }
        "title" => {
            title = Some(nonempty_string(value, "window rule title")?);
            Ok(())
        }
        "dialog" => {
            dialog = Some(boolean_value(value, "window rule dialog")?);
            Ok(())
        }
        "transient" => {
            transient = Some(boolean_value(value, "window rule transient")?);
            Ok(())
        }
        "workspace" => {
            workspace = Some(
                integer_value(value, "window rule workspace", 1, 10)?
                    .try_into()
                    .map_err(|_| schema_error("window rule workspace is outside 1..=10"))?,
            );
            Ok(())
        }
        "monitor" => {
            monitor = Some(nonempty_string(value, "window rule monitor")?);
            Ok(())
        }
        "floating" => {
            floating = Some(boolean_value(value, "window rule floating")?);
            Ok(())
        }
        "focus" => {
            focus = Some(boolean_value(value, "window rule focus")?);
            Ok(())
        }
        "size" => {
            size = Some(parse_size(value)?);
            Ok(())
        }
        "position" => {
            position = Some(parse_position(value)?);
            Ok(())
        }
        "maximized" => {
            maximized = Some(boolean_value(value, "window rule maximized")?);
            Ok(())
        }
        "fullscreen" => {
            fullscreen = Some(boolean_value(value, "window rule fullscreen")?);
            Ok(())
        }
        "adaptive_sync" => {
            adaptive_sync = Some(boolean_value(value, "window rule adaptive_sync")?);
            Ok(())
        }
        "stacking" => {
            stacking = Some(parse_stacking(value)?);
            Ok(())
        }
        "corner_radius" => {
            corner_radius = Some(CornerRadius::uniform(integer_value(
                value,
                "window rule corner_radius",
                0,
                i32::from(WindowConfig::MAX_CORNER_RADIUS),
            )? as u16));
            Ok(())
        }
        _ => Err(schema_error(format!("unknown window rule field `{key}`"))),
    })?;

    let matcher =
        RuleMatcher::new(backend, app_id, title, dialog, transient).map_err(schema_error)?;
    let policy = OpeningPolicy {
        workspace,
        monitor,
        floating,
        focus,
        size,
        position,
        maximized,
        fullscreen,
        adaptive_sync,
        stacking,
        corner_radius,
    }
    .validated()
    .map_err(|error| schema_error(error.to_string()))?;
    Ok(WindowRule::new(matcher, policy))
}

fn parse_backend(value: Value) -> mlua::Result<ViewBackend> {
    let value = string_value(value, "window rule backend")?;
    match value.as_str() {
        "xdg" => Ok(ViewBackend::Xdg),
        "xwayland" => Ok(ViewBackend::XWayland),
        _ => Err(schema_error("window rule backend must be xdg or xwayland")),
    }
}

fn parse_size(value: Value) -> mlua::Result<RuleSize> {
    let table = table_value(value, "window rule size")?;
    validate_pair_shape(&table, "window rule size")?;
    Ok(RuleSize::new(
        parse_length(table.raw_get::<Value>(1)?, "window rule size width")?,
        parse_length(table.raw_get::<Value>(2)?, "window rule size height")?,
    ))
}

fn parse_position(value: Value) -> mlua::Result<RulePosition> {
    match value {
        Value::String(_) => {
            let value = string_value(value, "window rule position")?;
            let anchor = match value.as_str() {
                "center" => WindowAnchor::Center,
                "top-left" => WindowAnchor::TopLeft,
                "top" => WindowAnchor::Top,
                "top-right" => WindowAnchor::TopRight,
                "left" => WindowAnchor::Left,
                "right" => WindowAnchor::Right,
                "bottom-left" => WindowAnchor::BottomLeft,
                "bottom" => WindowAnchor::Bottom,
                "bottom-right" => WindowAnchor::BottomRight,
                _ => {
                    return Err(schema_error(format!(
                        "unknown window rule position `{value}`"
                    )));
                }
            };
            Ok(RulePosition::Anchor(anchor))
        }
        Value::Table(table) => {
            validate_pair_shape(&table, "window rule position")?;
            Ok(RulePosition::Coordinates(
                parse_length(table.raw_get::<Value>(1)?, "window rule position x")?,
                parse_length(table.raw_get::<Value>(2)?, "window rule position y")?,
            ))
        }
        value => Err(schema_error(format!(
            "window rule position must be an anchor string or pair, got {}",
            value.type_name()
        ))),
    }
}

fn parse_length(value: Value, field: &str) -> mlua::Result<RuleLength> {
    let number = match value {
        Value::Integer(value) => value as f64,
        Value::Number(value) => value,
        value => {
            return Err(schema_error(format!(
                "{field} must be a number, got {}",
                value.type_name()
            )));
        }
    };
    RuleLength::new(number).ok_or_else(|| {
        schema_error(format!(
            "{field} must be finite and greater than 0 through 16384"
        ))
    })
}

fn parse_stacking(value: Value) -> mlua::Result<WindowStacking> {
    let value = string_value(value, "window rule stacking")?;
    match value.as_str() {
        "normal" => Ok(WindowStacking::Normal),
        "above" => Ok(WindowStacking::Above),
        "below" => Ok(WindowStacking::Below),
        _ => Err(schema_error(
            "window rule stacking must be normal, above, or below",
        )),
    }
}

fn nonempty_string(value: Value, field: &str) -> mlua::Result<String> {
    let value = string_value(value, field)?;
    if value.is_empty() {
        return Err(schema_error(format!("{field} must not be empty")));
    }
    Ok(value)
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

fn validate_pair_shape(table: &Table, field: &str) -> mlua::Result<()> {
    if table.raw_len() != 2 {
        return Err(schema_error(format!(
            "{field} must contain exactly two values"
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
