use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table, Value};

use crate::{
    BindingAction, CycleDirection, DirectCommand, Direction, LayoutKind, LayoutResetScope,
    ResizeAxis, ResizeDirection,
    lua::{Candidate, boolean_value, for_each_field, integer_value, schema_error, string_value},
};

const ARGV_COUNT_LIMIT: usize = 32;
const ARGV_TOTAL_BYTES_LIMIT: usize = 4_096;

/// Actions whose Lua form consumes a third positional argument
const ACTIONS_WITH_ARGUMENT: [&str; 4] = ["spawn", "workspace", "workspace_move", "layout"];

/// Optional per-binding behavior declared after the action.
#[derive(Clone, Copy, Debug, Default)]
struct BindingOptions {
    allow_when_locked: bool,
}

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    let bind_candidate = Rc::clone(&candidate);
    sweets.set(
        "bind",
        lua.create_function(move |_, arguments: MultiValue| {
            let (spec, action, options) = parse_bind(arguments)?;
            bind_candidate
                .borrow_mut()
                .binding_builder_mut()
                .bind(spec, action, options.allow_when_locked)
                .map_err(schema_error)
        })?,
    )?;

    sweets.set(
        "unbind",
        lua.create_function(move |_, mut arguments: MultiValue| {
            if arguments.len() != 1 {
                return Err(schema_error("sweets.unbind expects exactly one argument"));
            }
            let Some(spec) = arguments.pop_front() else {
                return Err(schema_error("sweets.unbind requires a key specification"));
            };
            let spec = string_value(spec, "unbind key specification")?;
            candidate
                .borrow_mut()
                .binding_builder_mut()
                .unbind(spec)
                .map_err(schema_error)
        })?,
    )
}

fn parse_bind(mut arguments: MultiValue) -> mlua::Result<(String, BindingAction, BindingOptions)> {
    if !(2..=4).contains(&arguments.len()) {
        return Err(schema_error(
            "sweets.bind expects a key, action, optional argument, and optional options table",
        ));
    }
    let Some(spec) = arguments.pop_front() else {
        return Err(schema_error("sweets.bind requires a key specification"));
    };
    let Some(action) = arguments.pop_front() else {
        return Err(schema_error("sweets.bind requires an action"));
    };
    let spec = string_value(spec, "binding key specification")?;
    let action = string_value(action, "binding action")?;

    // An action that takes no argument would otherwise need a `nil` placeholder
    // before its options, which this configuration deliberately avoids
    let takes_argument = ACTIONS_WITH_ARGUMENT
        .iter()
        .any(|name| action.eq_ignore_ascii_case(name));
    let argument = if takes_argument {
        arguments.pop_front().unwrap_or(Value::Nil)
    } else {
        match arguments.front() {
            // A table here is the options; anything else stays the argument so
            // `reject_argument` reports it against the action that refused it
            Some(Value::Table(_)) => Value::Nil,
            _ => arguments.pop_front().unwrap_or(Value::Nil),
        }
    };
    let options = match arguments.pop_front() {
        Some(value) => parse_options(value)?,
        None => BindingOptions::default(),
    };
    if !arguments.is_empty() {
        return Err(schema_error("sweets.bind received too many arguments"));
    }
    Ok((spec, parse_action(&action, argument)?, options))
}

fn parse_options(value: Value) -> mlua::Result<BindingOptions> {
    let Value::Table(table) = value else {
        return Err(schema_error(
            "sweets.bind options must be a table, for example { allow_when_locked = true }",
        ));
    };
    let mut options = BindingOptions::default();
    for_each_field(table, "binding options", |key, value| match key.as_str() {
        "allow_when_locked" => {
            options.allow_when_locked = boolean_value(value, "binding option allow_when_locked")?;
            Ok(())
        }
        _ => Err(schema_error(format!("unknown binding option `{key}`"))),
    })?;
    Ok(options)
}

fn parse_action(name: &str, argument: Value) -> mlua::Result<BindingAction> {
    if name.eq_ignore_ascii_case("spawn") {
        return Ok(BindingAction::Spawn(parse_direct_command(
            argument, "spawn",
        )?));
    }
    if name.eq_ignore_ascii_case("workspace") {
        return Ok(BindingAction::SwitchWorkspace(workspace(argument)?));
    }
    if name.eq_ignore_ascii_case("workspace_move") {
        return Ok(BindingAction::MoveToWorkspace(workspace(argument)?));
    }
    if name.eq_ignore_ascii_case("layout") {
        let name = string_value(argument, "layout binding argument")?;
        let layout = LayoutKind::parse(&name).ok_or_else(|| {
            schema_error(
                "layout binding argument must be tile, monocle, centered, grid, columns, deck, or dwindle",
            )
        })?;
        return Ok(BindingAction::SetLayout(layout));
    }
    reject_argument(name, argument)?;

    let action = if name.eq_ignore_ascii_case("close") {
        BindingAction::Close
    } else if name.eq_ignore_ascii_case("quit") {
        BindingAction::Quit
    } else if name.eq_ignore_ascii_case("reload") {
        BindingAction::ReloadConfig
    } else if name.eq_ignore_ascii_case("dismiss_error") {
        BindingAction::DismissError
    } else if name.eq_ignore_ascii_case("toggle_shortcuts_inhibit") {
        BindingAction::ToggleShortcutsInhibit
    } else if name.eq_ignore_ascii_case("toggle_floating") {
        BindingAction::ToggleFloating
    } else if name.eq_ignore_ascii_case("workspace_previous") {
        BindingAction::SwitchToPreviousWorkspace
    } else if name.eq_ignore_ascii_case("special_toggle") {
        BindingAction::ToggleSpecialWorkspace
    } else if name.eq_ignore_ascii_case("special_move") {
        BindingAction::MoveToSpecialWorkspace
    } else if name.eq_ignore_ascii_case("toggle_fullscreen") {
        BindingAction::ToggleFullscreen
    } else if name.eq_ignore_ascii_case("toggle_maximize") {
        BindingAction::ToggleMaximize
    } else if name.eq_ignore_ascii_case("minimize") {
        BindingAction::Minimize
    } else if name.eq_ignore_ascii_case("restore_minimized") {
        BindingAction::RestoreMinimized
    } else if name.eq_ignore_ascii_case("focus_next") {
        BindingAction::FocusCycle(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("focus_prev") {
        BindingAction::FocusCycle(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("focus_last") {
        BindingAction::FocusLast
    } else if name.eq_ignore_ascii_case("focus_urgent") {
        BindingAction::FocusUrgent
    } else if name.eq_ignore_ascii_case("swap_with_master") {
        BindingAction::SwapWithMaster
    } else if name.eq_ignore_ascii_case("center_window") {
        BindingAction::CenterWindow
    } else if name.eq_ignore_ascii_case("cycle_layout") {
        BindingAction::CycleLayout(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("cycle_layout_reverse") {
        BindingAction::CycleLayout(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("reset_layout") {
        BindingAction::ResetLayout(LayoutResetScope::Current)
    } else if name.eq_ignore_ascii_case("reset_all_layouts") {
        BindingAction::ResetLayout(LayoutResetScope::All)
    } else if name.eq_ignore_ascii_case("cycle_master_position") {
        BindingAction::CycleMasterPosition(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("cycle_master_position_reverse") {
        BindingAction::CycleMasterPosition(CycleDirection::Previous)
    } else if let Some(direction) = named_direction(name, "focus_") {
        BindingAction::FocusDirection(direction)
    } else if let Some(direction) = named_direction(name, "focus_output_") {
        BindingAction::FocusOutput(direction)
    } else if let Some(direction) = named_direction(name, "move_output_") {
        BindingAction::MoveToOutput(direction)
    } else if let Some(direction) = named_direction(name, "move_floating_") {
        BindingAction::MoveFloating(direction)
    } else if let Some(direction) = named_direction(name, "move_") {
        BindingAction::MoveDirection(direction)
    } else if name.eq_ignore_ascii_case("resize_grow") {
        BindingAction::ResizeFocused {
            axis: ResizeAxis::Horizontal,
            direction: ResizeDirection::Grow,
        }
    } else if name.eq_ignore_ascii_case("resize_shrink") {
        BindingAction::ResizeFocused {
            axis: ResizeAxis::Horizontal,
            direction: ResizeDirection::Shrink,
        }
    } else if name.eq_ignore_ascii_case("resize_grow_vertical") {
        BindingAction::ResizeFocused {
            axis: ResizeAxis::Vertical,
            direction: ResizeDirection::Grow,
        }
    } else if name.eq_ignore_ascii_case("resize_shrink_vertical") {
        BindingAction::ResizeFocused {
            axis: ResizeAxis::Vertical,
            direction: ResizeDirection::Shrink,
        }
    } else if name.eq_ignore_ascii_case("resize_floating_grow") {
        BindingAction::ResizeFloating {
            axis: ResizeAxis::Horizontal,
            direction: ResizeDirection::Grow,
        }
    } else if name.eq_ignore_ascii_case("resize_floating_shrink") {
        BindingAction::ResizeFloating {
            axis: ResizeAxis::Horizontal,
            direction: ResizeDirection::Shrink,
        }
    } else if name.eq_ignore_ascii_case("resize_floating_grow_vertical") {
        BindingAction::ResizeFloating {
            axis: ResizeAxis::Vertical,
            direction: ResizeDirection::Grow,
        }
    } else if name.eq_ignore_ascii_case("resize_floating_shrink_vertical") {
        BindingAction::ResizeFloating {
            axis: ResizeAxis::Vertical,
            direction: ResizeDirection::Shrink,
        }
    } else {
        return Err(schema_error(format!("unknown binding action `{name}`")));
    };
    Ok(action)
}

fn named_direction(name: &str, prefix: &str) -> Option<Direction> {
    if !name
        .get(..prefix.len())
        .is_some_and(|candidate| candidate.eq_ignore_ascii_case(prefix))
    {
        return None;
    }
    let direction = name.get(prefix.len()..)?;
    if direction.eq_ignore_ascii_case("left") {
        Some(Direction::Left)
    } else if direction.eq_ignore_ascii_case("right") {
        Some(Direction::Right)
    } else if direction.eq_ignore_ascii_case("up") {
        Some(Direction::Up)
    } else if direction.eq_ignore_ascii_case("down") {
        Some(Direction::Down)
    } else {
        None
    }
}

fn workspace(value: Value) -> mlua::Result<u8> {
    let number = integer_value(value, "workspace binding argument", 1, 10)?;
    Ok(number as u8)
}

fn reject_argument(action: &str, argument: Value) -> mlua::Result<()> {
    if !argument.is_nil() {
        return Err(schema_error(format!(
            "binding action `{action}` does not accept an argument"
        )));
    }
    Ok(())
}

pub(crate) fn parse_direct_command(
    value: Value,
    owner: &'static str,
) -> mlua::Result<DirectCommand> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{owner} argument must be a direct argv table, for example {{ \"foot\" }}"
        )));
    };
    let length = table.raw_len();
    if length == 0 || length > ARGV_COUNT_LIMIT {
        return Err(schema_error(format!(
            "{owner} argv must contain 1..={ARGV_COUNT_LIMIT} strings"
        )));
    }

    let mut fields = 0;
    table.for_each::<Value, Value>(|key, _| {
        fields += 1;
        let Value::Integer(index) = key else {
            return Err(schema_error(format!(
                "{owner} argv keys must be consecutive integers"
            )));
        };
        if index < 1
            || usize::try_from(index)
                .ok()
                .is_none_or(|index| index > length)
        {
            return Err(schema_error(format!(
                "{owner} argv keys must be consecutive integers"
            )));
        }
        Ok(())
    })?;
    if fields != length {
        return Err(schema_error(format!("{owner} argv must not contain holes")));
    }

    let mut argv = Vec::with_capacity(length);
    let mut total_bytes = 0;
    for index in 1..=length {
        let value = table.raw_get::<Value>(index)?;
        let argument = string_value(value, &format!("{owner} argv[{index}]"))?;
        total_bytes += argument.len();
        if total_bytes > ARGV_TOTAL_BYTES_LIMIT {
            return Err(schema_error(format!(
                "{owner} argv exceeds {ARGV_TOTAL_BYTES_LIMIT} total bytes"
            )));
        }
        argv.push(argument);
    }
    if argv[0].is_empty() {
        return Err(schema_error(format!(
            "{owner} executable must not be empty"
        )));
    }
    Ok(DirectCommand::new(argv))
}
