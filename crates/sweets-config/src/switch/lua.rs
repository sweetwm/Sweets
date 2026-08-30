use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table};

use crate::{
    SwitchBinding, SwitchTrigger,
    binding::lua::parse_direct_command,
    lua::{Candidate, schema_error, string_value},
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "bind_switch",
        lua.create_function(move |_, mut arguments: MultiValue| {
            if arguments.len() != 3 {
                return Err(schema_error(
                    "sweets.bind_switch expects a selector, spawn, and direct argv table",
                ));
            }
            let selector = arguments
                .pop_front()
                .ok_or_else(|| schema_error("sweets.bind_switch requires a selector"))?;
            let action = arguments
                .pop_front()
                .ok_or_else(|| schema_error("sweets.bind_switch requires an action"))?;
            let command = arguments
                .pop_front()
                .ok_or_else(|| schema_error("sweets.bind_switch requires a command"))?;
            let selector = string_value(selector, "switch selector")?;
            let trigger = SwitchTrigger::parse(&selector).ok_or_else(|| {
                schema_error(
                    "switch selector must be lid:closed, lid:open, tablet_mode:on, or tablet_mode:off",
                )
            })?;
            let action = string_value(action, "switch action")?;
            if !action.eq_ignore_ascii_case("spawn") {
                return Err(schema_error("switch action must be spawn"));
            }
            let command = parse_direct_command(command, "switch spawn")?;
            candidate
                .borrow_mut()
                .switch_binding_builder_mut()
                .push(SwitchBinding::new(trigger, command))
                .map_err(schema_error)
        })?,
    )
}
