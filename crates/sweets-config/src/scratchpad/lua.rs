use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use super::{MAX_SCRATCHPADS, ScratchpadConfig, ScratchpadName};
use crate::{
    RuleLength, RulePosition, RuleSize, WindowAnchor,
    binding::lua::parse_direct_command,
    lua::{Candidate, for_each_field, schema_error, string_value},
    rule::lua::{parse_live_window_matcher, parse_position, parse_size},
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "scratchpad",
        lua.create_function(move |_, (name, table): (Value, Table)| {
            // not `String`: mlua would turn an unquoted number into a name
            let name = string_value(name, "sweets.scratchpad name")?;
            let name = ScratchpadName::parse(&name).ok_or_else(|| {
                schema_error("scratchpad name must be 1..=32 ASCII letters, digits, `_` or `-`")
            })?;
            let mut candidate = candidate.borrow_mut();
            if candidate.scratchpad_seen.contains(&name) {
                return Err(schema_error(format!(
                    "duplicate scratchpad `{name}` in this layer"
                )));
            }
            let definition = parse(name.clone(), table)?;
            let definitions = candidate.config.scratchpads_mut();
            if let Some(existing) = definitions.iter_mut().find(|entry| entry.name() == &name) {
                *existing = definition;
            } else {
                if definitions.len() == MAX_SCRATCHPADS {
                    return Err(schema_error(format!(
                        "scratchpad count exceeds {MAX_SCRATCHPADS}"
                    )));
                }
                definitions.push(definition);
            }
            candidate.scratchpad_seen.push(name);
            Ok(())
        })?,
    )
}

fn parse(name: ScratchpadName, table: Table) -> mlua::Result<ScratchpadConfig> {
    let mut command = None;
    let mut matcher = None;
    let mut size = RuleSize::new(
        RuleLength::new(0.8).ok_or_else(|| schema_error("invalid default width"))?,
        RuleLength::new(0.5).ok_or_else(|| schema_error("invalid default height"))?,
    );
    let mut position = RulePosition::Anchor(WindowAnchor::Center);
    let mut hide_on_focus_loss = false;
    let mut exclusive = false;
    let mut sticky = false;
    for_each_field(table, "scratchpad", |field, value| {
        match field.as_str() {
            "command" => command = Some(parse_direct_command(value, "scratchpad.command")?),
            "match" => matcher = Some(parse_live_window_matcher(value, "scratchpad.match")?),
            "size" => size = parse_size(value, "scratchpad.size")?,
            "position" => position = parse_position(value, "scratchpad.position")?,
            "hide_on_focus_loss" => {
                hide_on_focus_loss =
                    crate::lua::boolean_value(value, "scratchpad.hide_on_focus_loss")?
            }
            "exclusive" => exclusive = crate::lua::boolean_value(value, "scratchpad.exclusive")?,
            "sticky" => sticky = crate::lua::boolean_value(value, "scratchpad.sticky")?,
            _ => return Err(schema_error(format!("unknown scratchpad field `{field}`"))),
        }
        Ok(())
    })?;
    Ok(ScratchpadConfig {
        name,
        command: command.ok_or_else(|| schema_error("scratchpad.command is required"))?,
        matcher: matcher.ok_or_else(|| schema_error("scratchpad.match is required"))?,
        size,
        position,
        hide_on_focus_loss,
        exclusive,
        sticky,
    })
}
