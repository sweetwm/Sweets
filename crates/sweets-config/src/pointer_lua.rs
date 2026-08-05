use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table};

use crate::lua::{Candidate, boolean_value, for_each_field, schema_error, string_value};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "pointer",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.pointer_seen {
                return Err(schema_error("sweets.pointer may be declared only once"));
            }
            candidate.pointer_seen = true;
            parse(table, &mut candidate.config)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config) -> mlua::Result<()> {
    for_each_field(table, "pointer", |key, value| match key.as_str() {
        "follow_focus" => {
            let follow = boolean_value(value, "pointer.follow_focus")?;
            config.pointer_mut().set_follow_focus(follow);
            Ok(())
        }
        "follow_focus_behavior" => {
            let behavior = string_value(value, "pointer.follow_focus_behavior")?;
            let behavior = crate::FollowFocusBehavior::parse(&behavior).ok_or_else(|| {
                schema_error("pointer.follow_focus_behavior must be center or remember")
            })?;
            config.pointer_mut().set_follow_focus_behavior(behavior);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown pointer field `{key}`"))),
    })
}
