use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table};

use crate::lua::{Candidate, boolean_value, for_each_field, integer_value, schema_error};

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
        "focus_follows_mouse" => {
            let follow = boolean_value(value, "pointer.focus_follows_mouse")?;
            config.pointer_mut().set_focus_follows_mouse(follow);
            Ok(())
        }
        "focus_follows_mouse_threshold" => {
            let threshold = integer_value(value, "pointer.focus_follows_mouse_threshold", 0, 100)?;
            config
                .pointer_mut()
                .set_focus_follows_mouse_threshold(threshold as u16);
            Ok(())
        }
        "focus_under_pointer_on_close" => {
            let enabled = boolean_value(value, "pointer.focus_under_pointer_on_close")?;
            config
                .pointer_mut()
                .set_focus_under_pointer_on_close(enabled);
            Ok(())
        }
        "follow_focus" => {
            let follow = boolean_value(value, "pointer.follow_focus")?;
            config.pointer_mut().set_follow_focus(follow);
            Ok(())
        }
        "swallow_focus_click" => {
            let swallow = boolean_value(value, "pointer.swallow_focus_click")?;
            config.pointer_mut().set_swallow_focus_click(swallow);
            Ok(())
        }
        "follow_focus_restore" => {
            let restore = boolean_value(value, "pointer.follow_focus_restore")?;
            config.pointer_mut().set_follow_focus_restore(restore);
            Ok(())
        }
        "follow_workspace" => {
            let follow = boolean_value(value, "pointer.follow_workspace")?;
            config.pointer_mut().set_follow_workspace(follow);
            Ok(())
        }
        "follow_new_window" => {
            let follow = boolean_value(value, "pointer.follow_new_window")?;
            config.pointer_mut().set_follow_new_window(follow);
            Ok(())
        }
        "follow_new_window_dialogs" => {
            let follow = boolean_value(value, "pointer.follow_new_window_dialogs")?;
            config.pointer_mut().set_follow_new_window_dialogs(follow);
            Ok(())
        }
        "hide_when_following" => {
            let hide = boolean_value(value, "pointer.hide_when_following")?;
            config.pointer_mut().set_hide_when_following(hide);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown pointer field `{key}`"))),
    })
}
