use std::{cell::RefCell, num::NonZeroUsize, rc::Rc};

use mlua::{Function, Lua, MultiValue, Table, Value};

use crate::{
    BindingAction, ColumnOutputTarget, ColumnSide, ColumnTarget, CycleDirection, DirectCommand,
    Direction, FocusUrgentFallback, FocusWindowMode, GapsTarget, InputSelector,
    KeyboardLayoutTarget, LayoutKind, LayoutResetScope, MasterCountChange, MonitorPower,
    MonitorPowerTarget, RecentWindowsFilter, RecentWindowsScope, RecentWindowsSelection,
    ResizeAxis, ResizeCorner, ResizeDirection, ResizeMode, SpecialName, StackingToggle,
    binding::{
        BINDING_ACTION_LIMIT, BindOptions, BindingContext, BindingCooldown, BindingDescription,
        BindingLayout, BindingOptions, DeclaredAction,
    },
    lua::{Candidate, boolean_value, for_each_field, integer_value, schema_error, string_value},
};

const ARGV_COUNT_LIMIT: usize = 32;
const ARGV_TOTAL_BYTES_LIMIT: usize = 4_096;

/// actions whose Lua form consumes a third positional argument
const ACTIONS_WITH_ARGUMENT: [&str; 22] = [
    "spawn",
    "focus_window",
    "focus_output",
    "move_output",
    "move_column_output",
    "workspace",
    "workspace_move",
    "workspace_move_column",
    "move_column_to",
    "focus_column",
    "set_column_width",
    "strip_step",
    "layout",
    "keyboard_layout",
    "mode",
    "toggle_input",
    "monitor_power",
    "focus_last",
    "recent_next",
    "recent_previous",
    "resize_window",
    "set_floating_geometry",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BindEntry {
    Key,
    Button,
    Scroll,
}

#[derive(Default)]
struct ParsedBindingOptions {
    common: BindingOptions,
    hold: Option<Box<super::hold::DeclaredHold>>,
    release: Option<Box<DeclaredAction>>,
    spawn: Option<DirectCommand>,
    follow: Option<bool>,
    monitor: Option<MonitorPowerTarget>,
    all_modes_declared: bool,
}

impl BindEntry {
    const fn name(self) -> &'static str {
        match self {
            Self::Key => "sweets.bind",
            Self::Button => "sweets.bind_mouse",
            Self::Scroll => "sweets.bind_scroll",
        }
    }
}

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    for (entry, name) in [
        (BindEntry::Key, "bind"),
        (BindEntry::Button, "bind_mouse"),
        (BindEntry::Scroll, "bind_scroll"),
    ] {
        let entry_candidate = Rc::clone(&candidate);
        sweets.set(
            name,
            lua.create_function(move |lua, arguments: MultiValue| {
                let (spec, bind) = parse_bind(entry, arguments)?;
                let mut candidate = entry_candidate.borrow_mut();
                let origin = candidate.origin(lua);
                let builder = candidate.binding_builder_mut();
                match entry {
                    BindEntry::Key => builder.bind(spec, bind, origin),
                    BindEntry::Button => builder.bind_button(spec, bind, origin),
                    BindEntry::Scroll => builder.bind_scroll(spec, bind, origin),
                }
                .map_err(schema_error)
            })?,
        )?;
    }

    let mode_candidate = Rc::clone(&candidate);
    sweets.set(
        "mode",
        lua.create_function(move |lua, mut arguments: MultiValue| {
            if !(2..=3).contains(&arguments.len()) {
                return Err(schema_error(
                    "sweets.mode expects a name, a binding declaration function, and optional options",
                ));
            }
            let Some(name) = arguments.pop_front() else {
                return Err(schema_error("sweets.mode requires a mode name"));
            };
            let name = string_value(name, "mode name")?;
            let Some(Value::Function(body)) = arguments.pop_front() else {
                return Err(schema_error(
                    "sweets.mode requires a function declaring the mode's bindings",
                ));
            };
            let unmatched = parse_mode_options(arguments.pop_front())?;
            {
                let mut candidate = mode_candidate.borrow_mut();
                let origin = candidate.origin(lua);
                candidate
                    .binding_builder_mut()
                    .begin_mode(&name, unmatched, origin)
                    .map_err(schema_error)?;
            }
            // the body declares through the same borrow, so it runs with none
            // held and the mode is closed whether or not the body succeeded
            let outcome = Function::call::<()>(&body, ());
            mode_candidate.borrow_mut().binding_builder_mut().end_mode();
            outcome
        })?,
    )?;

    sweets.set(
        "unbind",
        lua.create_function(move |lua, mut arguments: MultiValue| {
            if !(1..=2).contains(&arguments.len()) {
                return Err(schema_error(
                    "sweets.unbind expects a trigger and optional options table",
                ));
            }
            let Some(spec) = arguments.pop_front() else {
                return Err(schema_error("sweets.unbind requires a key specification"));
            };
            let spec = string_value(spec, "unbind key specification")?;
            let (context, layout) = parse_unbind_options(arguments.pop_front())?;
            let mut candidate = candidate.borrow_mut();
            let origin = candidate.origin(lua);
            candidate
                .binding_builder_mut()
                .unbind(spec, context, layout, origin)
                .map_err(schema_error)
        })?,
    )
}

fn parse_context(value: Value) -> mlua::Result<BindingContext> {
    let name = string_value(value, "binding option context")?;
    BindingContext::parse(&name)
        .ok_or_else(|| schema_error("binding option context must be all or desktop"))
}

fn parse_layout(value: Value) -> mlua::Result<BindingLayout> {
    Ok(
        if boolean_value(value, "binding option layout_dependent")? {
            BindingLayout::Current
        } else {
            BindingLayout::LatinFallback
        },
    )
}

fn parse_unbind_options(value: Option<Value>) -> mlua::Result<(BindingContext, BindingLayout)> {
    let mut context = BindingContext::All;
    let mut layout = BindingLayout::default();
    let Some(value) = value else {
        return Ok((context, layout));
    };
    let Value::Table(table) = value else {
        return Err(schema_error("unbind options must be a table"));
    };
    for_each_field(table, "unbind options", |key, value| {
        match key.as_str() {
            "context" => context = parse_context(value)?,
            "layout_dependent" => layout = parse_layout(value)?,
            _ => return Err(schema_error(format!("unknown unbind option `{key}`"))),
        }
        Ok(())
    })?;
    Ok((context, layout))
}

fn parse_mode_options(value: Option<Value>) -> mlua::Result<Option<super::BindingModeUnmatched>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Value::Table(table) = value else {
        return Err(schema_error("binding mode options must be a table"));
    };
    let mut unmatched = None;
    for_each_field(table, "binding mode options", |key, value| {
        if key != "unmatched" {
            return Err(schema_error(format!("unknown binding mode option `{key}`")));
        }
        let value = string_value(value, "binding mode unmatched")?;
        unmatched = Some(match value.as_str() {
            "forward" => super::BindingModeUnmatched::Forward,
            "consume" => super::BindingModeUnmatched::Consume,
            "exit" => super::BindingModeUnmatched::Exit,
            _ => {
                return Err(schema_error(
                    "binding mode unmatched must be forward, consume, or exit",
                ));
            }
        });
        Ok(())
    })?;
    Ok(unmatched)
}

fn parse_bind(entry: BindEntry, mut arguments: MultiValue) -> mlua::Result<(String, BindOptions)> {
    let owner = entry.name();
    if !(2..=4).contains(&arguments.len()) {
        return Err(schema_error(format!(
            "{owner} expects a trigger, action, optional argument, and optional options table"
        )));
    }
    let Some(spec) = arguments.pop_front() else {
        return Err(schema_error(format!("{owner} requires a trigger")));
    };
    let Some(action) = arguments.pop_front() else {
        return Err(schema_error(format!("{owner} requires an action")));
    };
    let spec = string_value(spec, "binding trigger specification")?;
    let action = match action {
        Value::Table(table) => {
            let options = match arguments.pop_front() {
                Some(value) => parse_options(entry, value)?,
                None => ParsedBindingOptions::default(),
            };
            if !arguments.is_empty() {
                return Err(schema_error(format!("{owner} received too many arguments")));
            }
            let action = with_action_options(
                parse_action_list(table)?,
                options.spawn,
                options.follow,
                options.monitor,
            )?;
            return Ok((
                spec,
                BindOptions {
                    action,
                    options: options.common,
                    hold: options.hold,
                    release: options.release,
                    all_modes_declared: options.all_modes_declared,
                },
            ));
        }
        value => string_value(value, "binding action")?,
    };

    // an action that takes no argument would otherwise need a `nil` placeholder
    // before its options, which this configuration deliberately avoids
    let takes_argument = ACTIONS_WITH_ARGUMENT
        .iter()
        .any(|name| action.eq_ignore_ascii_case(name));
    let recent_action = action.eq_ignore_ascii_case("focus_last")
        || action.eq_ignore_ascii_case("recent_next")
        || action.eq_ignore_ascii_case("recent_previous");
    let resize_action = action.eq_ignore_ascii_case("resize_window");
    let argument = if takes_argument {
        match arguments.front() {
            Some(Value::Table(table))
                if (recent_action
                    && !table.contains_key("scope")?
                    && !table.contains_key("filter")?)
                    || (resize_action
                        && !table.contains_key("mode")?
                        && !table.contains_key("corner")?
                        && !table.contains_key("keep_aspect")?) =>
            {
                Value::Nil
            }
            _ => arguments.pop_front().unwrap_or(Value::Nil),
        }
    } else {
        match arguments.front() {
            // table here is the options, anything else stays the argument so
            // `reject_argument` reports it against the action that refused it
            Some(Value::Table(_)) => Value::Nil,
            _ => arguments.pop_front().unwrap_or(Value::Nil),
        }
    };
    let options = match arguments.pop_front() {
        Some(value) => parse_options(entry, value)?,
        None => ParsedBindingOptions::default(),
    };
    if !arguments.is_empty() {
        return Err(schema_error(format!("{owner} received too many arguments")));
    }
    let action = parse_action(&action, argument)?;
    let action = with_action_options(action, options.spawn, options.follow, options.monitor)?;
    Ok((
        spec,
        BindOptions {
            action,
            options: options.common,
            hold: options.hold,
            release: options.release,
            all_modes_declared: options.all_modes_declared,
        },
    ))
}

/// one bounded ordered list of the same typed actions the single form accepts
pub(crate) fn parse_action_list(table: Table) -> mlua::Result<DeclaredAction> {
    let count = checked_array_len(&table, "binding action list", 1, BINDING_ACTION_LIMIT)?;
    let mut actions = Vec::with_capacity(count);
    for index in 1..=count {
        let entry: Table = table.raw_get(index)?;
        let entry_count = checked_array_len(&entry, "binding action entry", 1, 2)?;
        let name = string_value(entry.raw_get(1)?, "binding action list member")?;
        let argument = if entry_count == 2 {
            entry.raw_get(2)?
        } else {
            Value::Nil
        };
        let action = parse_action(&name, argument)?;
        if matches!(&action, DeclaredAction::Action(action) if action.requires_button()) {
            return Err(schema_error(format!(
                "binding action list member {index} cannot start an interactive pointer grab"
            )));
        }
        if index != count
            && matches!(
                action,
                DeclaredAction::Action(BindingAction::Quit(_)) | DeclaredAction::Mode(_)
            )
        {
            return Err(schema_error(format!(
                "binding action list member {index} must be last because quit and mode end the current action context"
            )));
        }
        actions.push(action);
    }
    Ok(DeclaredAction::Actions(actions))
}

fn checked_array_len(
    table: &Table,
    context: &str,
    minimum: usize,
    maximum: usize,
) -> mlua::Result<usize> {
    let len = table.raw_len();
    if !(minimum..=maximum).contains(&len) {
        return Err(schema_error(format!(
            "{context} must have {minimum}..={maximum} consecutive entries"
        )));
    }
    let mut present = vec![false; len];
    for pair in table.clone().pairs::<Value, Value>() {
        let (key, _) = pair?;
        let Value::Integer(index) = key else {
            return Err(schema_error(format!(
                "{context} must contain only array entries"
            )));
        };
        let Ok(index) = usize::try_from(index) else {
            return Err(schema_error(format!(
                "{context} has an invalid array index"
            )));
        };
        if index == 0 || index > len {
            return Err(schema_error(format!(
                "{context} has an invalid array index"
            )));
        }
        present[index - 1] = true;
    }
    if present.iter().any(|present| !present) {
        return Err(schema_error(format!("{context} must be consecutive")));
    }
    Ok(len)
}

fn parse_options(entry: BindEntry, value: Value) -> mlua::Result<ParsedBindingOptions> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{} options must be a table, for example {{ allow_when_locked = true }}",
            entry.name()
        )));
    };
    let mut options = ParsedBindingOptions::default();
    for_each_field(table, "binding options", |key, value| match key.as_str() {
        "context" => {
            if entry == BindEntry::Key {
                return Err(schema_error(
                    "binding option context is accepted only by pointer bindings",
                ));
            }
            options.common.context = parse_context(value)?;
            Ok(())
        }
        "layout_dependent" => {
            if entry != BindEntry::Key {
                return Err(schema_error(
                    "binding option layout_dependent is accepted only by sweets.bind",
                ));
            }
            options.common.layout = parse_layout(value)?;
            Ok(())
        }
        "allow_extra_modifiers" => {
            if entry != BindEntry::Key {
                return Err(schema_error(
                    "binding option allow_extra_modifiers is accepted only by sweets.bind",
                ));
            }
            options.common.allow_extra_modifiers =
                boolean_value(value, "binding option allow_extra_modifiers")?;
            Ok(())
        }
        "allow_inhibiting" => {
            if entry != BindEntry::Key {
                return Err(schema_error(format!(
                    "binding option allow_inhibiting is accepted only by sweets.bind; {} is a pointer binding and shortcut inhibition is keyboard-only",
                    entry.name()
                )));
            }
            options.common.allow_inhibiting =
                boolean_value(value, "binding option allow_inhibiting")?;
            Ok(())
        }
        "allow_when_locked" => {
            options.common.allow_when_locked =
                boolean_value(value, "binding option allow_when_locked")?;
            Ok(())
        }
        "all_modes" => {
            options.common.all_modes = boolean_value(value, "binding option all_modes")?;
            options.all_modes_declared = true;
            Ok(())
        }
        "show_in_overlay" => {
            options.common.show_in_overlay =
                boolean_value(value, "binding option show_in_overlay")?;
            Ok(())
        }
        "cooldown" => {
            let millis = integer_value(
                value,
                "binding option cooldown",
                0,
                BindingCooldown::MAX_MILLIS,
            )?;
            options.common.cooldown = BindingCooldown::from_millis(millis as u16);
            Ok(())
        }
        "hold" => {
            if entry != BindEntry::Key {
                return Err(schema_error(
                    "binding option hold is accepted only by sweets.bind",
                ));
            }
            options.hold = Some(Box::new(super::hold::parse(value)?));
            Ok(())
        }
        "release" => {
            if entry != BindEntry::Key {
                return Err(schema_error(
                    "binding option release is accepted only by sweets.bind",
                ));
            }
            let Value::Table(table) = value else {
                return Err(schema_error("binding release must be a table"));
            };
            let (mut action, mut argument) = (Value::Nil, Value::Nil);
            for_each_field(table, "binding release", |key, value| {
                match key.as_str() {
                    "action" => action = value,
                    "argument" => argument = value,
                    _ => {
                        return Err(schema_error(format!(
                            "unknown binding release field `{key}`"
                        )));
                    }
                }
                Ok(())
            })?;
            let name = string_value(action, "binding release action")?;
            options.release = Some(Box::new(parse_action(&name, argument)?));
            Ok(())
        }
        "repeating" => {
            options.common.repeat = boolean_value(value, "binding option repeating")?;
            Ok(())
        }
        "on" => {
            if entry != BindEntry::Key {
                return Err(schema_error(
                    "binding option on is accepted only by sweets.bind",
                ));
            }
            let edge = string_value(value, "binding option on")?;
            match edge.as_str() {
                "press" => options.common.on_release = false,
                "release" => options.common.on_release = true,
                _ => return Err(schema_error("binding option on must be press or release")),
            }
            Ok(())
        }
        "description" => {
            let text = string_value(value, "binding option description")?;
            options.common.description =
                Some(BindingDescription::parse(&text).map_err(schema_error)?);
            Ok(())
        }
        "category" => {
            let text = string_value(value, "binding option category")?;
            options.common.category =
                Some(super::binding_label(&text, "category", 128).map_err(schema_error)?);
            Ok(())
        }
        "spawn" => {
            options.spawn = Some(parse_direct_command(value, "binding option spawn")?);
            Ok(())
        }
        "follow" => {
            options.follow = Some(boolean_value(value, "binding option follow")?);
            Ok(())
        }
        "monitor" => {
            let selector = monitor_target(value, "monitor_power binding option monitor")?;
            options.monitor = Some(if selector.connector() == Some("all") {
                MonitorPowerTarget::All
            } else {
                MonitorPowerTarget::Output(selector)
            });
            Ok(())
        }
        _ => Err(schema_error(format!("unknown binding option `{key}`"))),
    })?;
    Ok(options)
}

fn with_action_options(
    mut action: DeclaredAction,
    spawn: Option<DirectCommand>,
    follow: Option<bool>,
    monitor: Option<MonitorPowerTarget>,
) -> mlua::Result<DeclaredAction> {
    if let Some(monitor) = monitor {
        let DeclaredAction::Action(BindingAction::MonitorPower(_, target)) = &mut action else {
            return Err(schema_error(
                "binding option monitor is accepted only by an individual monitor_power binding",
            ));
        };
        *target = monitor;
    }
    if follow.is_some() {
        match &mut action {
            DeclaredAction::Action(
                BindingAction::MoveToWorkspace(_, choice)
                | BindingAction::MoveColumnToWorkspace(_, choice)
                | BindingAction::MoveToRelativeWorkspace(_, choice)
                | BindingAction::MoveToEmptyWorkspace(choice)
                | BindingAction::MoveOrWorkspace(_, choice),
            ) => *choice = follow,
            DeclaredAction::Actions(_) => {
                return Err(schema_error(
                    "binding option follow cannot be used with an action list",
                ));
            }
            _ => {
                return Err(schema_error(
                    "binding option follow is accepted only by workspace move or move_or_workspace bindings",
                ));
            }
        }
    }
    let Some(spawn) = spawn else {
        return Ok(action);
    };
    match action {
        DeclaredAction::Action(BindingAction::ToggleSpecialWorkspace { name, spawn: None }) => Ok(
            DeclaredAction::Action(BindingAction::ToggleSpecialWorkspace {
                name,
                spawn: Some(spawn),
            }),
        ),
        DeclaredAction::Action(BindingAction::SwitchWorkspace {
            number,
            spawn: None,
        }) => Ok(DeclaredAction::Action(BindingAction::SwitchWorkspace {
            number,
            spawn: Some(spawn),
        })),
        DeclaredAction::Action(BindingAction::FocusWindow {
            matcher,
            spawn: None,
        }) => Ok(DeclaredAction::Action(BindingAction::FocusWindow {
            matcher,
            spawn: Some(spawn),
        })),
        DeclaredAction::Actions(_) => Err(schema_error(
            "binding option spawn cannot be used with an action list",
        )),
        _ => Err(schema_error(
            "binding option spawn is accepted only by special_toggle, workspace, or focus_window",
        )),
    }
}

pub(crate) fn parse_action(name: &str, argument: Value) -> mlua::Result<DeclaredAction> {
    if name.eq_ignore_ascii_case("tab") || name.eq_ignore_ascii_case("tab_move") {
        let selection = match argument {
            Value::Integer(index) if (1..=u16::MAX as i64).contains(&index) => {
                crate::TabSelection::Index(index as u16)
            }
            Value::String(value) => match value.to_str()?.as_ref() {
                "next" => crate::TabSelection::Cycle(CycleDirection::Next),
                "prev" => crate::TabSelection::Cycle(CycleDirection::Previous),
                _ => {
                    return Err(schema_error(
                        "tab argument must be next, prev, or a one-based integer",
                    ));
                }
            },
            _ => {
                return Err(schema_error(
                    "tab argument must be next, prev, or a one-based integer",
                ));
            }
        };
        let action = if name.eq_ignore_ascii_case("tab_move") {
            let crate::TabSelection::Cycle(direction) = selection else {
                return Err(schema_error("tab_move argument must be next or prev"));
            };
            BindingAction::TabMove(direction)
        } else {
            BindingAction::Tab(selection)
        };
        return Ok(DeclaredAction::Action(action));
    }
    if name.eq_ignore_ascii_case("strip_step") {
        let direction = match string_value(argument, "strip_step argument")?.as_str() {
            "next" => CycleDirection::Next,
            "prev" => CycleDirection::Previous,
            _ => return Err(schema_error("strip_step argument must be next or prev")),
        };
        return Ok(DeclaredAction::Action(BindingAction::StripStep(direction)));
    }
    if name.eq_ignore_ascii_case("quit") {
        let mode = match argument {
            Value::Nil => super::QuitMode::Confirm,
            value => match string_value(value, "quit binding argument")?.as_str() {
                "now" => super::QuitMode::Now,
                "close_windows" => super::QuitMode::CloseWindows,
                _ => {
                    return Err(schema_error(
                        "quit binding argument must be now or close_windows",
                    ));
                }
            },
        };
        return Ok(DeclaredAction::Action(BindingAction::Quit(mode)));
    }
    if name.eq_ignore_ascii_case("mode") {
        // the named set may be declared by a later line or a later source, so
        // the reference is resolved once the whole configuration is known
        return Ok(DeclaredAction::Mode(string_value(
            argument,
            "mode binding argument",
        )?));
    }
    if name.eq_ignore_ascii_case("spawn") {
        return Ok(DeclaredAction::Action(BindingAction::Spawn(
            super::launch::parse_spawn(argument)?,
        )));
    }
    if name.eq_ignore_ascii_case("focus_window") {
        return Ok(DeclaredAction::Action(BindingAction::FocusWindow {
            matcher: std::sync::Arc::new(crate::rule::lua::parse_window_matcher(argument)?),
            spawn: None,
        }));
    }
    if name.eq_ignore_ascii_case("focus_urgent") {
        let fallback = match argument {
            Value::Nil => FocusUrgentFallback::None,
            Value::String(value) if value.to_str()?.as_ref() == "or_last" => {
                FocusUrgentFallback::Last
            }
            _ => return Err(schema_error("focus_urgent argument must be or_last")),
        };
        return Ok(DeclaredAction::Action(BindingAction::FocusUrgent(fallback)));
    }
    if name.eq_ignore_ascii_case("toggle_overview") {
        let style = match argument {
            Value::Nil => None,
            value => Some(crate::overview::lua::parse_style(
                value,
                "toggle_overview argument",
            )?),
        };
        return Ok(DeclaredAction::Action(BindingAction::ToggleOverview(style)));
    }
    if name.eq_ignore_ascii_case("workspace") {
        return Ok(DeclaredAction::Action(BindingAction::SwitchWorkspace {
            number: workspace(argument)?,
            spawn: None,
        }));
    }
    if name.eq_ignore_ascii_case("workspace_move") {
        return Ok(DeclaredAction::Action(BindingAction::MoveToWorkspace(
            workspace(argument)?,
            None,
        )));
    }
    if name.eq_ignore_ascii_case("workspace_move_column") {
        return Ok(DeclaredAction::Action(
            BindingAction::MoveColumnToWorkspace(workspace(argument)?, None),
        ));
    }
    if name.eq_ignore_ascii_case("move_column_to") || name.eq_ignore_ascii_case("focus_column") {
        let position = match argument {
            Value::Integer(value) => usize::try_from(value).ok().and_then(NonZeroUsize::new),
            _ => None,
        }
        .ok_or_else(|| {
            schema_error(format!(
                "{name} requires a positive integer column position"
            ))
        })?;
        let target = ColumnTarget::Position(position);
        let action = if name.eq_ignore_ascii_case("move_column_to") {
            BindingAction::MoveColumnTo(target)
        } else {
            BindingAction::FocusColumn(target)
        };
        return Ok(DeclaredAction::Action(action));
    }
    let scratchpad_action = match name.to_ascii_lowercase().as_str() {
        "scratchpad_toggle" => Some(crate::ScratchpadAction::Toggle),
        "scratchpad_show" => Some(crate::ScratchpadAction::Show),
        "scratchpad_hide" => Some(crate::ScratchpadAction::Hide),
        "scratchpad_release" => Some(crate::ScratchpadAction::Release),
        _ => None,
    };
    if let Some(action) = scratchpad_action {
        let text = string_value(argument, "scratchpad binding name")?;
        let name = crate::ScratchpadName::parse(&text).ok_or_else(|| {
            schema_error("scratchpad binding requires a plain name of 1..=32 bytes")
        })?;
        return Ok(DeclaredAction::Action(BindingAction::Scratchpad {
            name,
            action,
        }));
    }
    if name.eq_ignore_ascii_case("special_toggle") {
        return Ok(DeclaredAction::Action(
            BindingAction::ToggleSpecialWorkspace {
                name: special_name(argument, "special_toggle")?,
                spawn: None,
            },
        ));
    }
    if name.eq_ignore_ascii_case("special_move") {
        return Ok(DeclaredAction::Action(
            BindingAction::MoveToSpecialWorkspace(special_name(argument, "special_move")?),
        ));
    }
    let special_action = match name.to_ascii_lowercase().as_str() {
        "special_next" => Some(crate::SpecialViewAction::Next),
        "special_prev" => Some(crate::SpecialViewAction::Previous),
        "special_all" => Some(crate::SpecialViewAction::All),
        _ => None,
    };
    if let Some(action) = special_action {
        let label = match action {
            crate::SpecialViewAction::Next => "special_next",
            crate::SpecialViewAction::Previous => "special_prev",
            crate::SpecialViewAction::All => "special_all",
        };
        return Ok(DeclaredAction::Action(
            BindingAction::SelectSpecialWorkspace {
                name: special_name(argument, label)?,
                action,
            },
        ));
    }
    if name.eq_ignore_ascii_case("toggle_input") {
        let selector = string_value(argument, "toggle_input binding argument")?;
        let selector = InputSelector::parse(&selector).ok_or_else(|| {
            schema_error(format!(
                "`toggle_input` selector must be pointer, touchpad, mouse or name:TEXT, got `{selector}`"
            ))
        })?;
        return Ok(DeclaredAction::Action(BindingAction::ToggleInput(selector)));
    }
    if name.eq_ignore_ascii_case("keyboard_layout") {
        return Ok(DeclaredAction::Action(BindingAction::SetKeyboardLayout(
            keyboard_layout(argument)?,
        )));
    }
    if name.eq_ignore_ascii_case("monitor_power") {
        let state = string_value(argument, "monitor_power binding argument")?;
        let state = match state.to_ascii_lowercase().as_str() {
            "on" => MonitorPower::On,
            "off" => MonitorPower::Off,
            "toggle" => MonitorPower::Toggle,
            _ => {
                return Err(schema_error(
                    "monitor_power binding argument must be on, off, or toggle",
                ));
            }
        };
        return Ok(DeclaredAction::Action(BindingAction::MonitorPower(
            state,
            MonitorPowerTarget::Selected,
        )));
    }
    if name.eq_ignore_ascii_case("layout") {
        let name = string_value(argument, "layout binding argument")?;
        let layout = LayoutKind::parse(&name).ok_or_else(|| {
            schema_error(
                "layout binding argument must be tile, monocle, centered, grid, columns, deck, dwindle, or scrolling",
            )
        })?;
        return Ok(DeclaredAction::Action(BindingAction::SetLayout(layout)));
    }
    if name.eq_ignore_ascii_case("focus_last") {
        let selection = if argument.is_nil() {
            None
        } else {
            Some(recent_windows_selection(
                argument,
                RecentWindowsScope::Workspace,
            )?)
        };
        return Ok(DeclaredAction::Action(BindingAction::FocusLast(selection)));
    }
    if name.eq_ignore_ascii_case("recent_next") {
        return Ok(DeclaredAction::Action(BindingAction::RecentWindows {
            direction: CycleDirection::Next,
            selection: recent_windows_selection(argument, RecentWindowsScope::All)?,
        }));
    }
    if name.eq_ignore_ascii_case("recent_previous") {
        return Ok(DeclaredAction::Action(BindingAction::RecentWindows {
            direction: CycleDirection::Previous,
            selection: recent_windows_selection(argument, RecentWindowsScope::All)?,
        }));
    }
    if name.eq_ignore_ascii_case("gaps_grow") {
        return Ok(DeclaredAction::Action(BindingAction::ChangeGaps {
            target: gaps_target(argument)?,
            direction: ResizeDirection::Grow,
        }));
    }
    if name.eq_ignore_ascii_case("gaps_shrink") {
        return Ok(DeclaredAction::Action(BindingAction::ChangeGaps {
            target: gaps_target(argument)?,
            direction: ResizeDirection::Shrink,
        }));
    }
    if name.eq_ignore_ascii_case("focus_output") {
        return Ok(DeclaredAction::Action(BindingAction::FocusOutputTarget(
            monitor_target(argument, "focus_output")?,
        )));
    }
    if name.eq_ignore_ascii_case("move_output") {
        return Ok(DeclaredAction::Action(BindingAction::MoveToOutputTarget(
            monitor_target(argument, "move_output")?,
        )));
    }
    if name.eq_ignore_ascii_case("move_column_output") {
        return Ok(DeclaredAction::Action(BindingAction::MoveColumnToOutput(
            ColumnOutputTarget::Monitor(monitor_target(argument, "move_column_output")?),
        )));
    }
    if name.eq_ignore_ascii_case("set_floating_geometry") {
        return Ok(DeclaredAction::Action(BindingAction::SetFloatingGeometry(
            std::sync::Arc::new(super::FloatingGeometryPreset::parse(argument)?),
        )));
    }
    if name.eq_ignore_ascii_case("set_column_width") {
        return Ok(DeclaredAction::Action(BindingAction::SetColumnWidth(
            crate::scrolling::lua::column_width_value(argument, "set_column_width argument")?,
        )));
    }
    if name.eq_ignore_ascii_case("resize_window") {
        let (keep_aspect, mode) = resize_window_argument(argument)?;
        return Ok(DeclaredAction::Action(BindingAction::ResizeWindow {
            keep_aspect,
            mode,
        }));
    }
    if let Some(direction) = named_direction(name, "move_floating_") {
        let action = if argument.is_nil() {
            BindingAction::MoveFloating(direction)
        } else {
            edge_argument(argument, name)?;
            BindingAction::MoveFloatingToEdge(direction)
        };
        return Ok(DeclaredAction::Action(action));
    }
    if let Some(direction) = named_direction(name, "grow_floating_") {
        edge_argument(argument, name)?;
        return Ok(DeclaredAction::Action(BindingAction::GrowFloatingToEdge(
            direction,
        )));
    }
    reject_argument(name, argument)?;

    let action = if name.eq_ignore_ascii_case("noop") {
        BindingAction::Noop
    } else if name.eq_ignore_ascii_case("launch_terminal") {
        BindingAction::LaunchTerminal
    } else if name.eq_ignore_ascii_case("close") {
        BindingAction::Close
    } else if name.eq_ignore_ascii_case("close_recent_selection") {
        BindingAction::CloseRecentSelection
    } else if name.eq_ignore_ascii_case("force_close") {
        BindingAction::ForceClose
    } else if name.eq_ignore_ascii_case("reload") {
        BindingAction::ReloadConfig
    } else if name.eq_ignore_ascii_case("dismiss_error") {
        BindingAction::DismissError
    } else if name.eq_ignore_ascii_case("hide_cursor") {
        BindingAction::HideCursor
    } else if name.eq_ignore_ascii_case("show_cursor") {
        BindingAction::ShowCursor
    } else if name.eq_ignore_ascii_case("show_bindings") {
        BindingAction::ShowBindings
    } else if name.eq_ignore_ascii_case("toggle_shortcuts_inhibit") {
        BindingAction::ToggleShortcutsInhibit
    } else if name.eq_ignore_ascii_case("toggle_floating") {
        BindingAction::ToggleFloating
    } else if name.eq_ignore_ascii_case("toggle_all_floating") {
        BindingAction::ToggleAllFloating
    } else if name.eq_ignore_ascii_case("toggle_open_as_floating") {
        BindingAction::ToggleOpenAsFloating
    } else if name.eq_ignore_ascii_case("raise_floating") {
        BindingAction::RaiseFloating
    } else if name.eq_ignore_ascii_case("lower_floating") {
        BindingAction::LowerFloating
    } else if name.eq_ignore_ascii_case("toggle_above") {
        BindingAction::ToggleStacking(StackingToggle::Above)
    } else if name.eq_ignore_ascii_case("toggle_below") {
        BindingAction::ToggleStacking(StackingToggle::Below)
    } else if name.eq_ignore_ascii_case("toggle_overview_hints") {
        BindingAction::ToggleOverviewHints
    } else if name.eq_ignore_ascii_case("toggle_opacity") {
        BindingAction::ToggleOpacity
    } else if name.eq_ignore_ascii_case("toggle_gaming_mode") {
        BindingAction::ToggleGamingMode
    } else if name.eq_ignore_ascii_case("toggle_debug_damage") {
        BindingAction::ToggleDebugDamage
    } else if name.eq_ignore_ascii_case("toggle_pin") {
        BindingAction::TogglePin
    } else if name.eq_ignore_ascii_case("workspace_previous") {
        BindingAction::SwitchToPreviousWorkspace
    } else if name.eq_ignore_ascii_case("workspace_empty") {
        BindingAction::SwitchToEmptyWorkspace
    } else if name.eq_ignore_ascii_case("workspace_move_empty") {
        BindingAction::MoveToEmptyWorkspace(None)
    } else if name.eq_ignore_ascii_case("workspace_relative_next") {
        BindingAction::SwitchRelativeWorkspace(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("workspace_relative_prev") {
        BindingAction::SwitchRelativeWorkspace(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("workspace_move_relative_next") {
        BindingAction::MoveToRelativeWorkspace(CycleDirection::Next, None)
    } else if name.eq_ignore_ascii_case("workspace_move_relative_prev") {
        BindingAction::MoveToRelativeWorkspace(CycleDirection::Previous, None)
    } else if name.eq_ignore_ascii_case("toggle_fullscreen") {
        BindingAction::ToggleFullscreen
    } else if name.eq_ignore_ascii_case("toggle_windowed_fullscreen") {
        BindingAction::ToggleWindowedFullscreen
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
    } else if name.eq_ignore_ascii_case("focus_floating") {
        BindingAction::FocusWindowMode(FocusWindowMode::Floating)
    } else if name.eq_ignore_ascii_case("focus_tiled") {
        BindingAction::FocusWindowMode(FocusWindowMode::Tiled)
    } else if name.eq_ignore_ascii_case("focus_floating_toggle") {
        BindingAction::FocusWindowMode(FocusWindowMode::Toggle)
    } else if name.eq_ignore_ascii_case("swap_with_master") {
        BindingAction::SwapWithMaster
    } else if name.eq_ignore_ascii_case("rotate_next") {
        BindingAction::RotateStack(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("rotate_prev") {
        BindingAction::RotateStack(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("move_next") {
        BindingAction::MoveCycle(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("move_prev") {
        BindingAction::MoveCycle(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("focus_master") {
        BindingAction::FocusMaster
    } else if name.eq_ignore_ascii_case("focus_output_next") {
        BindingAction::FocusOutputCycle(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("focus_output_prev") {
        BindingAction::FocusOutputCycle(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("workspace_swap_output_next") {
        BindingAction::SwapWorkspaceOutputCycle(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("workspace_swap_output_prev") {
        BindingAction::SwapWorkspaceOutputCycle(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("move_output_next") {
        BindingAction::MoveToOutputCycle(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("move_output_prev") {
        BindingAction::MoveToOutputCycle(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("move_column_output_next") {
        BindingAction::MoveColumnToOutput(ColumnOutputTarget::Cycle(CycleDirection::Next))
    } else if name.eq_ignore_ascii_case("move_column_output_prev") {
        BindingAction::MoveColumnToOutput(ColumnOutputTarget::Cycle(CycleDirection::Previous))
    } else if name.eq_ignore_ascii_case("move_output_keep_number_next") {
        BindingAction::MoveToOutputCycleKeepNumber(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("move_output_keep_number_prev") {
        BindingAction::MoveToOutputCycleKeepNumber(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("center_window") {
        BindingAction::CenterWindow
    } else if name.eq_ignore_ascii_case("center_visible_columns") {
        BindingAction::CenterVisibleColumns
    } else if name.eq_ignore_ascii_case("move_window") {
        BindingAction::MoveWindow
    } else if name.eq_ignore_ascii_case("pan_strip") {
        BindingAction::PanStrip
    } else if name.eq_ignore_ascii_case("cycle_layout") {
        BindingAction::CycleLayout(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("cycle_layout_reverse") {
        BindingAction::CycleLayout(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("reset_layout") {
        BindingAction::ResetLayout(LayoutResetScope::Current)
    } else if name.eq_ignore_ascii_case("reset_all_layouts") {
        BindingAction::ResetLayout(LayoutResetScope::All)
    } else if name.eq_ignore_ascii_case("toggle_gaps") {
        BindingAction::ToggleGaps
    } else if name.eq_ignore_ascii_case("cycle_master_position") {
        BindingAction::CycleMasterPosition(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("cycle_master_position_reverse") {
        BindingAction::CycleMasterPosition(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("add_master") {
        BindingAction::ChangeMasterCount(MasterCountChange::Add)
    } else if name.eq_ignore_ascii_case("remove_master") {
        BindingAction::ChangeMasterCount(MasterCountChange::Remove)
    } else if name.eq_ignore_ascii_case("consume_or_expel_left") {
        BindingAction::ConsumeOrExpel(ColumnSide::Left)
    } else if name.eq_ignore_ascii_case("consume_or_expel_right") {
        BindingAction::ConsumeOrExpel(ColumnSide::Right)
    } else if name.eq_ignore_ascii_case("move_column_left") {
        BindingAction::MoveColumn(ColumnSide::Left)
    } else if name.eq_ignore_ascii_case("move_column_right") {
        BindingAction::MoveColumn(ColumnSide::Right)
    } else if name.eq_ignore_ascii_case("move_column_first") {
        BindingAction::MoveColumnTo(ColumnTarget::First)
    } else if name.eq_ignore_ascii_case("move_column_last") {
        BindingAction::MoveColumnTo(ColumnTarget::Last)
    } else if name.eq_ignore_ascii_case("focus_column_first") {
        BindingAction::FocusColumn(ColumnTarget::First)
    } else if name.eq_ignore_ascii_case("focus_column_last") {
        BindingAction::FocusColumn(ColumnTarget::Last)
    } else if name.eq_ignore_ascii_case("cycle_member_size") {
        BindingAction::CycleMemberSize(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("cycle_member_size_reverse") {
        BindingAction::CycleMemberSize(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("reset_member_size") {
        BindingAction::ResetMemberSize
    } else if name.eq_ignore_ascii_case("cycle_column_width") {
        BindingAction::CycleColumnWidth(CycleDirection::Next)
    } else if name.eq_ignore_ascii_case("cycle_column_width_reverse") {
        BindingAction::CycleColumnWidth(CycleDirection::Previous)
    } else if name.eq_ignore_ascii_case("toggle_full_width") {
        BindingAction::ToggleFullWidth
    } else if name.eq_ignore_ascii_case("group_toggle") {
        BindingAction::GroupToggle
    } else if name.eq_ignore_ascii_case("group_lock_toggle") {
        BindingAction::GroupLockToggle
    } else if name.eq_ignore_ascii_case("tab_bar_show") {
        BindingAction::TabBar(crate::TabBarAction::Show)
    } else if name.eq_ignore_ascii_case("tab_bar_hide") {
        BindingAction::TabBar(crate::TabBarAction::Hide)
    } else if name.eq_ignore_ascii_case("tab_bar_toggle") {
        BindingAction::TabBar(crate::TabBarAction::Toggle)
    } else if name.eq_ignore_ascii_case("tab_bar_reset") {
        BindingAction::TabBar(crate::TabBarAction::Reset)
    } else if name.eq_ignore_ascii_case("group_leave") {
        BindingAction::GroupLeave
    } else if let Some(direction) = named_direction(name, "group_join_") {
        BindingAction::GroupJoin(direction)
    } else if name.eq_ignore_ascii_case("expand_column") {
        BindingAction::ExpandColumn
    } else if let Some(direction) = named_direction(name, "focus_or_workspace_") {
        BindingAction::FocusOrWorkspace(direction)
    } else if let Some(direction) = named_direction(name, "focus_") {
        BindingAction::FocusDirection(direction)
    } else if let Some(direction) = named_direction(name, "focus_output_") {
        BindingAction::FocusOutput(direction)
    } else if let Some(direction) = named_direction(name, "workspace_swap_output_") {
        BindingAction::SwapWorkspaceOutput(direction)
    } else if let Some(direction) = named_direction(name, "move_output_keep_number_") {
        BindingAction::MoveToOutputKeepNumber(direction)
    } else if let Some(direction) = named_direction(name, "move_output_") {
        BindingAction::MoveToOutput(direction)
    } else if let Some(direction) = named_direction(name, "move_column_output_") {
        BindingAction::MoveColumnToOutput(ColumnOutputTarget::Direction(direction))
    } else if let Some(direction) = named_direction(name, "move_or_workspace_") {
        BindingAction::MoveOrWorkspace(direction, None)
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
    Ok(DeclaredAction::Action(action))
}

fn edge_argument(value: Value, action: &str) -> mlua::Result<()> {
    let target = string_value(value, &format!("{action} binding argument"))?;
    if target != "edge" {
        return Err(schema_error(format!(
            "binding action `{action}` argument must be edge"
        )));
    }
    Ok(())
}

fn resize_window_argument(value: Value) -> mlua::Result<(bool, ResizeMode)> {
    match value {
        Value::Nil => Ok((false, ResizeMode::default())),
        Value::Table(table) => {
            let mut keep_aspect = false;
            let mut mode = ResizeMode::default();
            let mut corner = None;
            for_each_field(table, "resize_window binding argument", |key, value| {
                match key.as_str() {
                    "keep_aspect" => {
                        keep_aspect = boolean_value(value, "resize_window keep_aspect")?;
                    }
                    "corner" => corner = Some(resize_corner(value)?),
                    "mode" => {
                        mode = resize_mode(&string_value(value, "resize_window mode")?)?;
                    }
                    _ => {
                        return Err(schema_error(format!(
                            "unknown resize_window binding field `{key}`"
                        )));
                    }
                }
                Ok(())
            })?;
            if let Some(corner) = corner {
                if mode != ResizeMode::default() {
                    return Err(schema_error(
                        "resize_window corner requires mode = \"automatic\"",
                    ));
                }
                mode = ResizeMode::Corner(corner);
            }
            Ok((keep_aspect, mode))
        }
        value => {
            let name = string_value(value, "resize_window binding argument")?;
            if name == "keep_aspect" {
                Ok((true, ResizeMode::default()))
            } else if matches!(name.as_str(), "horizontal" | "vertical" | "directional") {
                Ok((false, resize_mode(&name)?))
            } else {
                let corner = parse_resize_corner(&name).map_err(|_| {
                    schema_error("resize_window argument must be keep_aspect, automatic, horizontal, vertical, directional, top_left, top_right, bottom_left, or bottom_right")
                })?;
                Ok((false, ResizeMode::Corner(corner)))
            }
        }
    }
}

fn resize_mode(name: &str) -> mlua::Result<ResizeMode> {
    match name {
        "automatic" => Ok(ResizeMode::default()),
        "horizontal" => Ok(ResizeMode::Horizontal),
        "vertical" => Ok(ResizeMode::Vertical),
        "directional" => Ok(ResizeMode::Directional),
        _ => Err(schema_error(
            "resize_window mode must be automatic, horizontal, vertical, or directional",
        )),
    }
}

fn resize_corner(value: Value) -> mlua::Result<ResizeCorner> {
    let name = string_value(value, "resize_window corner")?;
    parse_resize_corner(&name)
}

fn parse_resize_corner(name: &str) -> mlua::Result<ResizeCorner> {
    match name {
        "automatic" => Ok(ResizeCorner::Automatic),
        "top_left" => Ok(ResizeCorner::TopLeft),
        "top_right" => Ok(ResizeCorner::TopRight),
        "bottom_left" => Ok(ResizeCorner::BottomLeft),
        "bottom_right" => Ok(ResizeCorner::BottomRight),
        _ => Err(schema_error(
            "resize_window corner must be automatic, top_left, top_right, bottom_left, or bottom_right",
        )),
    }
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

/// the XKB group a keyboard_layout binding selects: next, prev, or a
/// one-based position in the configured layout list
fn keyboard_layout(value: Value) -> mlua::Result<KeyboardLayoutTarget> {
    if let Value::Integer(_) = value {
        let index = integer_value(
            value,
            "keyboard_layout binding argument",
            1,
            KeyboardLayoutTarget::MAX_INDEX,
        )?;
        return Ok(KeyboardLayoutTarget::Index(index as u8));
    }
    let name = string_value(value, "keyboard_layout binding argument")?;
    if name.eq_ignore_ascii_case("next") {
        return Ok(KeyboardLayoutTarget::Cycle(CycleDirection::Next));
    }
    if name.eq_ignore_ascii_case("prev") {
        return Ok(KeyboardLayoutTarget::Cycle(CycleDirection::Previous));
    }
    Err(schema_error(format!(
        "`keyboard_layout` argument must be next, prev, or 1..={}, got `{name}`",
        KeyboardLayoutTarget::MAX_INDEX
    )))
}

fn workspace(value: Value) -> mlua::Result<u8> {
    let number = integer_value(value, "workspace binding argument", 1, 10)?;
    Ok(number as u8)
}

fn recent_windows_selection(
    value: Value,
    default_scope: RecentWindowsScope,
) -> mlua::Result<RecentWindowsSelection> {
    let mut selection = RecentWindowsSelection {
        scope: default_scope,
        filter: RecentWindowsFilter::None,
    };
    if value.is_nil() {
        return Ok(selection);
    }
    if let Value::Table(table) = value {
        for_each_field(
            table,
            "recent-windows binding argument",
            |key, value| match key.as_str() {
                "scope" => {
                    selection.scope = recent_windows_scope(value)?;
                    Ok(())
                }
                "filter" => {
                    let filter = string_value(value, "recent-windows binding filter")?;
                    if filter == "app_id" {
                        selection.filter = RecentWindowsFilter::AppId;
                        Ok(())
                    } else {
                        Err(schema_error("recent-windows binding filter must be app_id"))
                    }
                }
                _ => Err(schema_error(format!(
                    "unknown recent-windows binding field `{key}`"
                ))),
            },
        )?;
    } else {
        selection.scope = recent_windows_scope(value)?;
    }
    Ok(selection)
}

fn recent_windows_scope(value: Value) -> mlua::Result<RecentWindowsScope> {
    let scope = string_value(value, "recent-windows binding scope")?;
    if scope.eq_ignore_ascii_case("workspace") {
        Ok(RecentWindowsScope::Workspace)
    } else if scope.eq_ignore_ascii_case("monitor") {
        Ok(RecentWindowsScope::Monitor)
    } else if scope.eq_ignore_ascii_case("all") {
        Ok(RecentWindowsScope::All)
    } else {
        Err(schema_error(
            "recent-windows binding scope must be workspace, monitor, or all",
        ))
    }
}

fn monitor_target(argument: Value, action: &'static str) -> mlua::Result<crate::MonitorSelector> {
    let selector = crate::output::lua::parse_selector(argument)?;
    if selector.connector() == Some("*") {
        return Err(schema_error(format!(
            "{action} does not accept the fallback `*`"
        )));
    }
    Ok(selector)
}

fn gaps_target(value: Value) -> mlua::Result<GapsTarget> {
    if value.is_nil() {
        return Ok(GapsTarget::Inner);
    }
    let target = string_value(value, "gaps binding target")?;
    if target.eq_ignore_ascii_case("inner") {
        Ok(GapsTarget::Inner)
    } else if target.eq_ignore_ascii_case("outer") {
        Ok(GapsTarget::Outer)
    } else {
        Err(schema_error("gaps binding target must be inner or outer"))
    }
}

/// the special workspace one binding addresses
fn special_name(argument: Value, action: &'static str) -> mlua::Result<SpecialName> {
    if argument.is_nil() {
        return Ok(SpecialName::default());
    }
    let name = string_value(argument, "special workspace binding argument")?;
    SpecialName::parse(&name).ok_or_else(|| {
        schema_error(format!(
            "`{action}` name must be 1..=32 characters of ASCII letters, digits, `_` or `-`"
        ))
    })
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
