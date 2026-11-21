use std::{collections::HashSet, ffi::OsString};

use sweets_ipc::{
    Action, BatchQuery, BatchQueryItem, BindsQuery, CycleDirection, Direction, EventFilter,
    EventReplayQuery, FocusedResize, InputId, KeepAwakeMode, KeyboardLayoutTarget, LayoutKind,
    LayoutResetScope, OutputId, OutputPower, PROTOCOL_VERSION, Request, RequestKind, ResizeAxis,
    ResizeDirection, Subscription, WindowDirection, WindowFloating, WindowFullscreen,
    WindowIconQuery, WindowId, WindowKeepAwake, WindowMaximized, WindowMinimized, WindowOutput,
    WindowPinned, WindowUrgent, WindowWorkspace, WorkspaceId, WorkspaceSelector,
};

use super::Error;

pub(super) struct Command {
    pub(super) request: Request,
    pub(super) json: bool,
    pub(super) help: bool,
    pub(super) streaming: bool,
    pub(super) identify_input: bool,
}

pub(super) fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Command, Error> {
    let mut arguments = arguments.collect::<Vec<_>>();
    let json = arguments
        .first()
        .is_some_and(|argument| argument == "--json");
    if json {
        arguments.remove(0);
    }
    if arguments.is_empty()
        || arguments.as_slice() == [OsString::from("--help")]
        || arguments.as_slice() == [OsString::from("-h")]
    {
        return Ok(Command {
            request: request(RequestKind::Version),
            json,
            help: true,
            streaming: false,
            identify_input: false,
        });
    }
    let words = arguments
        .iter()
        .map(|argument| argument.to_str())
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| usage("arguments must be valid UTF-8"))?;
    let kind = match words.as_slice() {
        ["version"] => RequestKind::Version,
        ["system-info"] => RequestKind::SystemInfo,
        ["outputs"] => RequestKind::Outputs,
        ["output", output] => RequestKind::Output(OutputId(bounded(output, "output ID")?)),
        ["workspaces"] => RequestKind::Workspaces,
        ["workspace", number] => RequestKind::Workspace(WorkspaceSelector {
            number: parse_workspace(number)?,
            output: None,
        }),
        ["workspace", number, output] => RequestKind::Workspace(WorkspaceSelector {
            number: parse_workspace(number)?,
            output: Some(OutputId(bounded(output, "output ID")?)),
        }),
        ["pointer"] => RequestKind::Pointer,
        ["keyboard"] => RequestKind::Keyboard,
        ["keyboard-layout", target] => action(Action::SetKeyboardLayout(match *target {
            "next" => KeyboardLayoutTarget::Cycle(CycleDirection::Next),
            "previous" | "prev" => KeyboardLayoutTarget::Cycle(CycleDirection::Previous),
            value => KeyboardLayoutTarget::Index(value.parse().map_err(|_| {
                usage("keyboard layout must be a zero-based index, next or previous")
            })?),
        })),
        ["batch", items @ ..] => RequestKind::Batch(parse_batch(items)?),
        ["replay-events", after, filters @ ..] => {
            RequestKind::ReplayEvents(parse_event_cursor(after, filters, "event replay")?)
        }
        ["resume-events", after, filters @ ..] => {
            RequestKind::ResumeEvents(parse_event_cursor(after, filters, "event resume")?)
        }
        ["scratchpads"] => RequestKind::Scratchpads,
        ["scratchpad", name] => RequestKind::Scratchpad(parse_scratchpad_name(name)?),
        ["scratchpad-show", name] => action(Action::ScratchpadShow(parse_scratchpad_name(name)?)),
        ["scratchpad-hide", name] => action(Action::ScratchpadHide(parse_scratchpad_name(name)?)),
        ["scratchpad-toggle", name] => {
            action(Action::ScratchpadToggle(parse_scratchpad_name(name)?))
        }
        ["scratchpad-release", name] => {
            action(Action::ScratchpadRelease(parse_scratchpad_name(name)?))
        }
        ["special-workspace"] => RequestKind::SpecialWorkspace,
        ["windows"] => RequestKind::Windows,
        ["pick-window"] => RequestKind::PickWindow,
        ["layers"] => RequestKind::Layers,
        ["captures"] => RequestKind::Captures,
        ["window", window] => RequestKind::Window(parse_window(window)?),
        ["window-rule", window] => RequestKind::WindowRule(parse_window(window)?),
        ["window-appearance", window] => RequestKind::WindowAppearance(parse_window(window)?),
        ["window-icon", window] => RequestKind::WindowIcon(WindowIconQuery {
            window: parse_window(window)?,
            size: None,
            scale: None,
        }),
        ["window-icon", window, size] => RequestKind::WindowIcon(WindowIconQuery {
            window: parse_window(window)?,
            size: Some(parse_icon_dimension(size, "icon size")?),
            scale: None,
        }),
        ["window-icon", window, size, scale] => RequestKind::WindowIcon(WindowIconQuery {
            window: parse_window(window)?,
            size: Some(parse_icon_dimension(size, "icon size")?),
            scale: Some(parse_icon_dimension(scale, "icon scale")?),
        }),
        ["identify-input"] => RequestKind::Subscribe(Subscription {
            filters: vec![EventFilter::InputActivity, EventFilter::Shutdown],
        }),
        ["input-activity"] => RequestKind::InputActivity,
        ["inputs"] => RequestKind::Inputs,
        ["input", input] => RequestKind::Input(InputId(bounded(input, "input ID")?)),
        ["frames"] => RequestKind::Frames,
        ["frame", output] => RequestKind::Frame(OutputId(bounded(output, "output ID")?)),
        ["config"] => RequestKind::Config,
        ["config-settings"] => RequestKind::ConfigSettings,
        ["status"] => RequestKind::Status,
        ["overview", "open"] => action(Action::SetOverview(true)),
        ["overview", "close"] => action(Action::SetOverview(false)),
        ["xwayland"] => RequestKind::Xwayland,
        ["binds"] => RequestKind::Binds(BindsQuery::default()),
        ["binds", mode] => RequestKind::Binds(BindsQuery {
            mode: Some(bounded(mode, "binding mode")?),
        }),
        ["subscribe", filters @ ..] => RequestKind::Subscribe(parse_subscription(filters)?),
        ["close"] => action(Action::Close),
        ["close-window", window] => action(Action::CloseWindow(parse_window(window)?)),
        ["force-close"] => action(Action::ForceClose),
        ["force-close-window", window] => action(Action::ForceCloseWindow(parse_window(window)?)),
        ["focus", direction] => action(Action::Focus(parse_direction(direction)?)),
        ["focus-window", window] => action(Action::FocusWindow(parse_window(window)?)),
        ["focus-output", direction] => action(Action::FocusOutput(parse_direction(direction)?)),
        ["focus-output-id", output] => action(Action::FocusOutputId(OutputId(bounded(
            output,
            "output ID",
        )?))),
        ["move", direction] => action(Action::Move(parse_direction(direction)?)),
        ["move-to-output", direction] => action(Action::MoveToOutput(parse_direction(direction)?)),
        ["move-to-output-keep-number", direction] => {
            action(Action::MoveToOutputKeepNumber(parse_direction(direction)?))
        }
        ["move-window-to-output", window, direction] => {
            action(Action::MoveWindowToOutput(WindowDirection {
                window: parse_window(window)?,
                direction: parse_direction(direction)?,
            }))
        }
        ["move-window-to-output-id", window, output] => {
            action(Action::MoveWindowToOutputId(WindowOutput {
                window: parse_window(window)?,
                output: OutputId(bounded(output, "output ID")?),
            }))
        }
        ["switch-workspace", number] => action(Action::SwitchWorkspace(parse_workspace(number)?)),
        ["cycle-workspace"] => action(Action::CycleWorkspace(CycleDirection::Next)),
        ["cycle-workspace", direction] => {
            action(Action::CycleWorkspace(parse_cycle_direction(direction)?))
        }
        ["workspace-previous"] => action(Action::SwitchToPreviousWorkspace),
        ["move-to-workspace", number] => action(Action::MoveToWorkspace(parse_workspace(number)?)),
        ["move-window-to-workspace", window, number] => {
            action(Action::MoveWindowToWorkspace(WindowWorkspace {
                window: parse_window(window)?,
                workspace: parse_workspace(number)?,
                output: None,
            }))
        }
        ["move-window-to-workspace", window, number, output] => {
            action(Action::MoveWindowToWorkspace(WindowWorkspace {
                window: parse_window(window)?,
                workspace: parse_workspace(number)?,
                output: Some(OutputId(bounded(output, "output ID")?)),
            }))
        }
        ["special-toggle"] => action(Action::ToggleSpecialWorkspace(None)),
        ["special-toggle", name] => {
            action(Action::ToggleSpecialWorkspace(Some((*name).to_owned())))
        }
        ["special-move"] => action(Action::MoveToSpecialWorkspace(None)),
        ["special-move", name] => action(Action::MoveToSpecialWorkspace(Some((*name).to_owned()))),
        ["toggle-floating"] => action(Action::ToggleFloating),
        ["raise-floating"] => action(Action::RaiseFloating),
        ["lower-floating"] => action(Action::LowerFloating),
        ["set-window-floating", window, floating] => {
            action(Action::SetWindowFloating(WindowFloating {
                window: parse_window(window)?,
                floating: parse_on_off(floating, "floating state")?,
            }))
        }
        ["window-keep-awake", window, mode] => action(Action::WindowKeepAwake(WindowKeepAwake {
            window: parse_window(window)?,
            mode: match *mode {
                "on" => KeepAwakeMode::On,
                "reset" => KeepAwakeMode::Reset,
                _ => {
                    return Err(Error::Usage(
                        "keep-awake mode must be on or reset".to_owned(),
                    ));
                }
            },
        })),
        ["set-window-floating-geometry", window, fields @ ..] => {
            action(Action::SetWindowFloatingGeometry(super::geometry::parse(
                parse_window(window)?,
                fields,
            )?))
        }
        ["set-window-pinned", window, pinned] => action(Action::SetWindowPinned(WindowPinned {
            window: parse_window(window)?,
            pinned: parse_on_off(pinned, "pinned state")?,
        })),
        ["set-window-urgent", window, urgent] => action(Action::SetWindowUrgent(WindowUrgent {
            window: parse_window(window)?,
            urgent: parse_on_off(urgent, "urgency")?,
        })),
        ["set-window-minimized", window, minimized] => {
            action(Action::SetWindowMinimized(WindowMinimized {
                window: parse_window(window)?,
                minimized: parse_on_off(minimized, "minimized state")?,
            }))
        }
        ["set-window-maximized", window, maximized] => {
            action(Action::SetWindowMaximized(WindowMaximized {
                window: parse_window(window)?,
                maximized: parse_on_off(maximized, "maximized state")?,
            }))
        }
        ["set-window-fullscreen", window, fullscreen] => {
            action(Action::SetWindowFullscreen(WindowFullscreen {
                window: parse_window(window)?,
                fullscreen: parse_on_off(fullscreen, "fullscreen state")?,
            }))
        }
        ["toggle-fullscreen"] => action(Action::ToggleFullscreen),
        ["toggle-windowed-fullscreen"] => action(Action::ToggleWindowedFullscreen),
        ["toggle-maximize"] => action(Action::ToggleMaximize),
        ["minimize"] => action(Action::Minimize),
        ["restore-minimized"] => action(Action::RestoreMinimized),
        ["layout", layout] => action(Action::SetLayout(parse_layout(layout)?)),
        ["cycle-layout"] => action(Action::CycleLayout(CycleDirection::Next)),
        ["cycle-layout", direction] => {
            action(Action::CycleLayout(parse_cycle_direction(direction)?))
        }
        ["reset-layout"] => action(Action::ResetLayout(LayoutResetScope::Current)),
        ["reset-layout", scope] => action(Action::ResetLayout(parse_reset_scope(scope)?)),
        ["cycle-master-position"] => action(Action::CycleMasterPosition(CycleDirection::Next)),
        ["cycle-master-position", direction] => action(Action::CycleMasterPosition(
            parse_cycle_direction(direction)?,
        )),
        ["resize", axis, direction] => action(Action::ResizeFocused(FocusedResize {
            axis: parse_resize_axis(axis)?,
            direction: parse_resize_direction(direction)?,
        })),
        ["reload"] => action(Action::Reload),
        ["gaming-mode", "on"] => action(Action::SetGamingMode(true)),
        ["gaming-mode", "off"] => action(Action::SetGamingMode(false)),
        ["gaming-mode", "toggle"] => action(Action::ToggleGamingMode),
        ["debug-damage", enabled] => action(Action::SetDebugDamage(parse_on_off(
            enabled,
            "debug damage",
        )?)),
        ["set-binding-mode", name] => action(Action::SetBindingMode((*name).to_owned())),
        ["reset-binding-mode"] => action(Action::ResetBindingMode),
        ["output-transform", output, transform] => {
            action(Action::OutputTransform(sweets_ipc::OutputTransform {
                output: OutputId(bounded(output, "output name")?),
                transform: match *transform {
                    "normal" => sweets_ipc::Transform::Normal,
                    "rotate90" => sweets_ipc::Transform::Rotate90,
                    "rotate180" => sweets_ipc::Transform::Rotate180,
                    "rotate270" => sweets_ipc::Transform::Rotate270,
                    "flipped" => sweets_ipc::Transform::Flipped,
                    "flipped90" => sweets_ipc::Transform::Flipped90,
                    "flipped180" => sweets_ipc::Transform::Flipped180,
                    "flipped270" => sweets_ipc::Transform::Flipped270,
                    _ => {
                        return Err(usage(
                            "invalid output transform; use normal, rotate90, rotate180, rotate270, flipped, flipped90, flipped180 or flipped270",
                        ));
                    }
                },
            }))
        }
        ["output-power", output, power] => action(Action::OutputPower(OutputPower {
            output: OutputId(bounded(output, "output name")?),
            powered: parse_on_off(power, "output power")?,
        })),
        ["quit"] => action(Action::Quit),
        ["quit", "--close-windows"] => RequestKind::QuitCloseWindows,
        _ => return Err(usage("unknown command or wrong number of arguments")),
    };
    let streaming = matches!(
        kind,
        RequestKind::Subscribe(_) | RequestKind::ResumeEvents(_)
    );
    Ok(Command {
        request: request(kind),
        json,
        help: false,
        streaming,
        identify_input: words.as_slice() == ["identify-input"],
    })
}

fn parse_batch(values: &[&str]) -> Result<BatchQuery, Error> {
    let mut items = Vec::new();
    let mut cost = 0_usize;
    let mut index = 0;
    while index < values.len() {
        let (item, consumed) = match values[index] {
            "--window" if index + 1 < values.len() => {
                (BatchQueryItem::Window(parse_window(values[index + 1])?), 2)
            }
            "--output" if index + 1 < values.len() => (
                BatchQueryItem::Output(OutputId(bounded(values[index + 1], "output ID")?)),
                2,
            ),
            "--input" if index + 1 < values.len() => (
                BatchQueryItem::Input(InputId(bounded(values[index + 1], "input ID")?)),
                2,
            ),
            "--frame" if index + 1 < values.len() => (
                BatchQueryItem::Frame(OutputId(bounded(values[index + 1], "output ID")?)),
                2,
            ),
            "--workspace" if index + 1 < values.len() => (
                BatchQueryItem::Workspace(WorkspaceSelector {
                    number: parse_workspace(values[index + 1])?,
                    output: None,
                }),
                2,
            ),
            "--workspace-at" if index + 2 < values.len() => (
                BatchQueryItem::Workspace(WorkspaceSelector {
                    number: parse_workspace(values[index + 1])?,
                    output: Some(OutputId(bounded(values[index + 2], "output ID")?)),
                }),
                3,
            ),
            "--window" | "--output" | "--input" | "--frame" | "--workspace" | "--workspace-at" => {
                return Err(usage("batch selector is missing an argument"));
            }
            _ => {
                return Err(usage(
                    "batch selectors must be --window, --output, --input, --frame, --workspace, or --workspace-at",
                ));
            }
        };
        if items.len() == sweets_ipc::MAX_BATCH_ITEMS {
            return Err(usage("batch query contains too many items"));
        }
        cost = cost
            .checked_add(item.cost())
            .ok_or_else(|| usage("batch query exceeds the response cost budget"))?;
        if cost > sweets_ipc::MAX_BATCH_COST {
            return Err(usage("batch query exceeds the response cost budget"));
        }
        items.push(item);
        index += consumed;
    }
    if items.is_empty() {
        return Err(usage("batch query requires at least one selector"));
    }
    Ok(BatchQuery { items })
}

fn parse_subscription(values: &[&str]) -> Result<Subscription, Error> {
    Ok(Subscription {
        filters: parse_filters(values, "subscribe")?,
    })
}

fn parse_filters(values: &[&str], context: &str) -> Result<Vec<EventFilter>, Error> {
    let filters = match values {
        ["all"] => EventFilter::ALL.to_vec(),
        [] => {
            return Err(usage(&format!(
                "{context} requires one or more event filters"
            )));
        }
        values => values
            .iter()
            .map(|value| parse_filter(value))
            .collect::<Result<Vec<_>, _>>()?,
    };
    let unique = filters.iter().copied().collect::<HashSet<_>>();
    if unique.len() != filters.len() {
        return Err(usage(&format!("{context} event filters must be unique")));
    }
    Ok(filters)
}

fn parse_event_cursor(
    after: &str,
    filters: &[&str],
    context: &str,
) -> Result<EventReplayQuery, Error> {
    let after = after.parse::<u64>().map_err(|_| {
        usage(&format!(
            "{context} sequence must be a non-negative integer"
        ))
    })?;
    let filters = parse_filters(filters, context)?;
    Ok(EventReplayQuery { after, filters })
}

fn parse_filter(value: &str) -> Result<EventFilter, Error> {
    EventFilter::ALL
        .into_iter()
        .find(|filter| filter.as_str() == value)
        .ok_or_else(|| {
            let names = EventFilter::ALL
                .iter()
                .map(|filter| filter.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            usage(&format!("event filter must be one of: {names}"))
        })
}

fn request(kind: RequestKind) -> Request {
    Request {
        version: PROTOCOL_VERSION,
        id: 1,
        request: kind,
    }
}

fn action(action: Action) -> RequestKind {
    RequestKind::Action(action)
}

fn parse_direction(value: &str) -> Result<Direction, Error> {
    match value {
        "left" => Ok(Direction::Left),
        "right" => Ok(Direction::Right),
        "up" => Ok(Direction::Up),
        "down" => Ok(Direction::Down),
        _ => Err(usage("direction must be left, right, up, or down")),
    }
}

fn parse_layout(value: &str) -> Result<LayoutKind, Error> {
    match value {
        "tile" => Ok(LayoutKind::Tile),
        "monocle" => Ok(LayoutKind::Monocle),
        "centered" => Ok(LayoutKind::Centered),
        "grid" => Ok(LayoutKind::Grid),
        "columns" => Ok(LayoutKind::Columns),
        "deck" => Ok(LayoutKind::Deck),
        "dwindle" => Ok(LayoutKind::Dwindle),
        "scrolling" => Ok(LayoutKind::Scrolling),
        _ => Err(usage(
            "layout must be tile, monocle, centered, grid, columns, deck, dwindle, or scrolling",
        )),
    }
}

fn parse_cycle_direction(value: &str) -> Result<CycleDirection, Error> {
    match value {
        "next" => Ok(CycleDirection::Next),
        "previous" | "prev" => Ok(CycleDirection::Previous),
        _ => Err(usage("cycle direction must be next or previous")),
    }
}

fn parse_reset_scope(value: &str) -> Result<LayoutResetScope, Error> {
    match value {
        "current" => Ok(LayoutResetScope::Current),
        "all" => Ok(LayoutResetScope::All),
        _ => Err(usage("layout reset scope must be current or all")),
    }
}

fn parse_resize_axis(value: &str) -> Result<ResizeAxis, Error> {
    match value {
        "horizontal" => Ok(ResizeAxis::Horizontal),
        "vertical" => Ok(ResizeAxis::Vertical),
        _ => Err(usage("resize axis must be horizontal or vertical")),
    }
}

fn parse_resize_direction(value: &str) -> Result<ResizeDirection, Error> {
    match value {
        "grow" => Ok(ResizeDirection::Grow),
        "shrink" => Ok(ResizeDirection::Shrink),
        _ => Err(usage("resize direction must be grow or shrink")),
    }
}

fn parse_on_off(value: &str, name: &str) -> Result<bool, Error> {
    match value {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(usage(&format!("{name} must be `on` or `off`"))),
    }
}

fn parse_workspace(value: &str) -> Result<WorkspaceId, Error> {
    let number = value
        .parse::<u8>()
        .ok()
        .filter(|number| (1..=10).contains(number))
        .ok_or_else(|| usage("workspace must be a number from 1 through 10"))?;
    Ok(WorkspaceId(number))
}

fn parse_window(value: &str) -> Result<WindowId, Error> {
    let number = value
        .parse::<u64>()
        .map_err(|_| usage("window ID must be a positive integer"))?;
    if number == 0 {
        return Err(usage("window ID must be a positive integer"));
    }
    Ok(WindowId(number))
}

fn parse_icon_dimension(value: &str, name: &str) -> Result<i32, Error> {
    match value.parse::<i32>() {
        Ok(parsed) if parsed > 0 => Ok(parsed),
        _ => Err(usage(&format!("{name} must be a positive integer"))),
    }
}

fn parse_scratchpad_name(value: &str) -> Result<String, Error> {
    sweets_config::ScratchpadName::parse(value)
        .map(|name| name.to_string())
        .ok_or_else(|| usage("scratchpad name must be 1..=32 ASCII letters, digits, `_` or `-`"))
}

fn bounded(value: &str, name: &str) -> Result<String, Error> {
    if value.is_empty() || value.len() > sweets_ipc::MAX_STRING_BYTES {
        return Err(usage(&format!(
            "{name} must contain 1 through {} bytes",
            sweets_ipc::MAX_STRING_BYTES
        )));
    }
    Ok(value.to_owned())
}

fn usage(message: &str) -> Error {
    Error::Usage(format!("{message}\n{}", help()))
}

pub(super) fn help() -> &'static str {
    // `\n\` continuations strip leading spaces, so each line is its own literal
    concat!(
        "Usage: sweets msg [--json] COMMAND [ARGUMENTS]\n",
        "\n",
        "Queries:\n",
        "  version | system-info | outputs | output OUTPUT_ID\n",
        "  workspaces | workspace NUMBER [OUTPUT_ID] | special-workspace\n",
        "  captures\n",
        "  scratchpads | scratchpad NAME\n",
        "  pointer | keyboard\n",
        "  pick-window | windows | window WINDOW_ID | window-rule WINDOW_ID | layers\n",
        "  window-appearance WINDOW_ID\n",
        "  window-icon WINDOW_ID [SIZE [SCALE]]\n",
        "  batch [--window ID] [--output ID] [--input ID] [--frame OUTPUT_ID]\n",
        "        [--workspace NUMBER]\n",
        "        [--workspace-at NUMBER OUTPUT_ID] ...\n",
        "  replay-events AFTER_SEQUENCE all|FILTER [FILTER ...]\n",
        "  inputs | input INPUT_ID | input-activity | frames | frame OUTPUT_ID\n",
        "  config | config-settings | status | xwayland | binds [MODE]\n",
        "\n",
        "Events:\n",
        "  identify-input\n",
        "  subscribe all\n",
        "  subscribe FILTER [FILTER ...]\n",
        "  resume-events AFTER_SEQUENCE all|FILTER [FILTER ...]\n",
        "\n",
        "Actions:\n",
        "  scratchpad-show NAME | scratchpad-hide NAME\n",
        "  scratchpad-toggle NAME | scratchpad-release NAME\n",
        "  close | close-window WINDOW_ID\n",
        "  force-close | force-close-window WINDOW_ID\n",
        "  focus DIRECTION | focus-output DIRECTION\n",
        "  focus-output-id OUTPUT_ID\n",
        "  keyboard-layout INDEX|next|previous\n",
        "  focus-window WINDOW_ID\n",
        "  move DIRECTION | move-to-output DIRECTION\n",
        "  move-to-output-keep-number DIRECTION\n",
        "  move-window-to-output WINDOW_ID DIRECTION\n",
        "  move-window-to-output-id WINDOW_ID OUTPUT_ID\n",
        "  switch-workspace NUMBER | workspace-previous\n",
        "  cycle-workspace [next|previous]\n",
        "  move-to-workspace NUMBER\n",
        "  move-window-to-workspace WINDOW_ID NUMBER [OUTPUT_ID]\n",
        "  special-toggle [NAME] | special-move [NAME]\n",
        "  toggle-floating | set-window-floating WINDOW_ID on|off\n",
        "  set-window-pinned WINDOW_ID on|off\n",
        "  set-window-urgent WINDOW_ID on|off\n",
        "  set-window-floating-geometry WINDOW_ID [width=N] [height=N] [anchor=NAME [x=N] [y=N]]\n",
        "  window-keep-awake WINDOW_ID on|reset\n",
        "  set-window-minimized WINDOW_ID on|off\n",
        "  set-window-maximized WINDOW_ID on|off\n",
        "  set-window-fullscreen WINDOW_ID on|off\n",
        "  toggle-fullscreen | toggle-windowed-fullscreen | toggle-maximize\n",
        "  minimize | restore-minimized | reload | quit [--close-windows]\n",
        "  gaming-mode on|off|toggle\n",
        "  debug-damage on|off\n",
        "  set-binding-mode NAME\n",
        "  reset-binding-mode\n",
        "  overview open|close\n",
        "  layout LAYOUT | cycle-layout [next|previous]\n",
        "  reset-layout [current|all]\n",
        "  cycle-master-position [next|previous]\n",
        "  resize horizontal|vertical grow|shrink\n",
        "  output-transform OUTPUT TRANSFORM\n",
        "  output-power OUTPUT|'*' on|off\n",
        "\n",
        "DIRECTION is left, right, up, or down.\n",
        "LAYOUT is tile, monocle, centered, grid, columns, deck, dwindle, or scrolling.\n",
        "FILTER is focus, window, window_metadata, scratchpad, layer, workspace, output,\n",
        "input, input_activity, keyboard, status, config, lock, or shutdown.\n",
    )
}

#[cfg(test)]
mod tests {
    use super::{help, parse};
    use std::ffi::OsString;
    use sweets_ipc::{
        Action, BatchQueryItem, CycleDirection, FocusedResize, LayoutKind, LayoutResetScope,
        RequestKind, ResizeAxis, ResizeDirection, WindowDirection, WindowFloating,
        WindowFullscreen, WindowId, WindowMaximized, WindowMinimized, WindowOutput,
        WindowWorkspace, WorkspaceId, WorkspaceSelector,
    };

    #[test]
    fn keyboard_layout_preserves_zero_based_indices_and_rejects_bad_targets() {
        use sweets_ipc::KeyboardLayoutTarget::{Cycle, Index};
        for (word, target) in [
            ("0", Index(0)),
            ("3", Index(3)),
            ("4294967295", Index(u32::MAX)),
            ("next", Cycle(CycleDirection::Next)),
            ("previous", Cycle(CycleDirection::Previous)),
            ("prev", Cycle(CycleDirection::Previous)),
        ] {
            let command = parse(["keyboard-layout", word].into_iter().map(OsString::from))
                .expect("layout target should parse");
            assert_eq!(
                command.request.request,
                RequestKind::Action(Action::SetKeyboardLayout(target))
            );
        }
        for arguments in [
            vec!["keyboard-layout"],
            vec!["keyboard-layout", "-1"],
            vec!["keyboard-layout", "4294967296"],
            vec!["keyboard-layout", "1.5"],
            vec!["keyboard-layout", "next", "0"],
            vec!["keyboard-layout", "unknown"],
        ] {
            assert!(parse(arguments.into_iter().map(OsString::from)).is_err());
        }
    }

    #[test]
    fn workspace_cycle_accepts_directions_and_rejects_invalid_arguments() {
        for (arguments, expected) in [
            (vec!["cycle-workspace"], CycleDirection::Next),
            (vec!["cycle-workspace", "next"], CycleDirection::Next),
            (
                vec!["cycle-workspace", "previous"],
                CycleDirection::Previous,
            ),
            (vec!["cycle-workspace", "prev"], CycleDirection::Previous),
        ] {
            let command = parse(arguments.into_iter().map(OsString::from))
                .expect("workspace cycle should parse");
            assert_eq!(
                command.request.request,
                RequestKind::Action(Action::CycleWorkspace(expected))
            );
        }
        for arguments in [
            vec!["cycle-workspace", "3"],
            vec!["cycle-workspace", "r+1"],
            vec!["cycle-workspace", "next", "previous"],
        ] {
            assert!(parse(arguments.into_iter().map(OsString::from)).is_err());
        }
    }

    #[test]
    fn gaming_mode_accepts_explicit_states_and_toggle() {
        for (word, expected) in [
            ("on", Action::SetGamingMode(true)),
            ("off", Action::SetGamingMode(false)),
            ("toggle", Action::ToggleGamingMode),
        ] {
            let command = parse([OsString::from("gaming-mode"), OsString::from(word)].into_iter())
                .expect("gaming mode action should parse");
            assert_eq!(command.request.request, RequestKind::Action(expected));
        }
        assert!(
            parse([OsString::from("gaming-mode"), OsString::from("maybe")].into_iter()).is_err()
        );
    }

    #[test]
    fn query_uses_integrated_msg_syntax() {
        let command = parse([OsString::from("outputs")].into_iter());
        let Ok(command) = command else {
            panic!("outputs command should parse");
        };
        assert!(matches!(command.request.request, RequestKind::Outputs));
        let output = parse([OsString::from("output"), OsString::from("DP-2")].into_iter())
            .expect("targeted output query should parse");
        assert!(matches!(
            output.request.request,
            RequestKind::Output(sweets_ipc::OutputId(ref output)) if output == "DP-2"
        ));
        let window = parse([OsString::from("window"), OsString::from("42")].into_iter())
            .expect("targeted window query should parse");
        assert!(matches!(
            window.request.request,
            RequestKind::Window(sweets_ipc::WindowId(42))
        ));
        let layers =
            parse([OsString::from("layers")].into_iter()).expect("layer-shell query should parse");
        assert!(matches!(layers.request.request, RequestKind::Layers));
        let workspace = parse([OsString::from("workspace"), OsString::from("3")].into_iter())
            .expect("targeted workspace query should parse");
        assert!(matches!(
            workspace.request.request,
            RequestKind::Workspace(WorkspaceSelector {
                number: WorkspaceId(3),
                output: None,
            })
        ));
        let workspace = parse(
            [
                OsString::from("workspace"),
                OsString::from("3"),
                OsString::from("DP-2"),
            ]
            .into_iter(),
        )
        .expect("output-qualified workspace query should parse");
        assert!(matches!(
            workspace.request.request,
            RequestKind::Workspace(WorkspaceSelector {
                number: WorkspaceId(3),
                output: Some(sweets_ipc::OutputId(ref output)),
            }) if output == "DP-2"
        ));
        let switch = parse([OsString::from("switch-workspace"), OsString::from("3")].into_iter())
            .expect("workspace switch action should parse");
        assert!(matches!(
            switch.request.request,
            RequestKind::Action(Action::SwitchWorkspace(WorkspaceId(3)))
        ));
        let frames = parse([OsString::from("frames")].into_iter());
        let Ok(frames) = frames else {
            panic!("frames command should parse");
        };
        assert!(matches!(frames.request.request, RequestKind::Frames));
        let input = parse([OsString::from("input"), OsString::from("event7")].into_iter())
            .expect("targeted input query should parse");
        assert!(matches!(
            input.request.request,
            RequestKind::Input(sweets_ipc::InputId(ref input)) if input == "event7"
        ));
        let frame = parse([OsString::from("frame"), OsString::from("DP-2")].into_iter())
            .expect("targeted frame query should parse");
        assert!(matches!(
            frame.request.request,
            RequestKind::Frame(sweets_ipc::OutputId(ref output)) if output == "DP-2"
        ));
        let rule = parse([OsString::from("window-rule"), OsString::from("42")].into_iter());
        let Ok(rule) = rule else {
            panic!("rule command should parse");
        };
        assert!(matches!(
            rule.request.request,
            RequestKind::WindowRule(sweets_ipc::WindowId(42))
        ));
        assert!(help().starts_with("Usage: sweets msg "));
        let special = parse([OsString::from("special-workspace")].into_iter())
            .expect("special workspace query should parse");
        assert!(matches!(
            special.request.request,
            RequestKind::SpecialWorkspace
        ));
        let toggle = parse([OsString::from("special-toggle")].into_iter())
            .expect("special toggle action should parse");
        assert!(matches!(
            toggle.request.request,
            RequestKind::Action(Action::ToggleSpecialWorkspace(None))
        ));
        let previous = parse([OsString::from("workspace-previous")].into_iter())
            .expect("previous workspace action should parse");
        assert!(matches!(
            previous.request.request,
            RequestKind::Action(Action::SwitchToPreviousWorkspace)
        ));
        assert!(
            parse([OsString::from("workspace-previous"), OsString::from("3")].into_iter()).is_err(),
            "the previous workspace action takes no argument"
        );
        for removed in [
            ["views", ""],
            ["view", "42"],
            ["rule", "42"],
            ["focus-view", "42"],
        ] {
            let arguments = removed
                .into_iter()
                .filter(|word| !word.is_empty())
                .map(OsString::from);
            assert!(parse(arguments).is_err());
        }
    }

    #[test]
    fn batch_queries_are_typed_bounded_and_ordered() {
        let batch = parse(
            [
                "batch",
                "--window",
                "42",
                "--output",
                "DP-2",
                "--input",
                "event7",
                "--frame",
                "DP-2",
                "--workspace-at",
                "4",
                "DP-1",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .expect("mixed batch query should parse");
        let RequestKind::Batch(batch) = batch.request.request else {
            panic!("batch command should produce a typed batch request");
        };
        assert_eq!(
            batch.items,
            [
                BatchQueryItem::Window(WindowId(42)),
                BatchQueryItem::Output(sweets_ipc::OutputId("DP-2".to_owned())),
                BatchQueryItem::Input(sweets_ipc::InputId("event7".to_owned())),
                BatchQueryItem::Frame(sweets_ipc::OutputId("DP-2".to_owned())),
                BatchQueryItem::Workspace(WorkspaceSelector {
                    number: WorkspaceId(4),
                    output: Some(sweets_ipc::OutputId("DP-1".to_owned())),
                }),
            ]
        );

        assert!(parse([OsString::from("batch")].into_iter()).is_err());
        let oversized = std::iter::once(OsString::from("batch")).chain(
            (0..=sweets_ipc::MAX_BATCH_ITEMS)
                .flat_map(|_| [OsString::from("--workspace"), OsString::from("1")]),
        );
        assert!(parse(oversized).is_err());
        let over_budget = std::iter::once(OsString::from("batch")).chain(
            (0..=(sweets_ipc::MAX_BATCH_COST / sweets_ipc::BATCH_WINDOW_COST))
                .flat_map(|_| [OsString::from("--window"), OsString::from("1")]),
        );
        assert!(parse(over_budget).is_err());
    }

    #[test]
    fn pointer_query_has_a_typed_one_shot_cli_form() {
        let command = parse([OsString::from("--json"), OsString::from("pointer")].into_iter())
            .expect("pointer query should parse");
        assert!(command.json);
        assert!(!command.streaming);
        assert!(matches!(command.request.request, RequestKind::Pointer));
        assert!(parse([OsString::from("pointer"), OsString::from("extra")].into_iter()).is_err());
    }

    #[test]
    fn event_replay_requires_a_sequence_and_unique_filters() {
        let replay = parse(
            ["replay-events", "37", "workspace", "window"]
                .into_iter()
                .map(OsString::from),
        )
        .expect("event replay should parse");
        assert!(matches!(
            replay.request.request,
            RequestKind::ReplayEvents(sweets_ipc::EventReplayQuery {
                after: 37,
                filters,
            }) if filters == [sweets_ipc::EventFilter::Workspace, sweets_ipc::EventFilter::Window]
        ));

        assert!(
            parse(
                ["replay-events", "37", "workspace", "workspace"]
                    .into_iter()
                    .map(OsString::from),
            )
            .is_err()
        );
        assert!(
            parse(
                ["replay-events", "future", "all"]
                    .into_iter()
                    .map(OsString::from),
            )
            .is_err()
        );

        let resume = parse(
            ["resume-events", "37", "workspace", "window"]
                .into_iter()
                .map(OsString::from),
        )
        .expect("event resume should parse");
        assert!(resume.streaming);
        assert!(matches!(
            resume.request.request,
            RequestKind::ResumeEvents(sweets_ipc::EventReplayQuery {
                after: 37,
                filters,
            }) if filters == [sweets_ipc::EventFilter::Workspace, sweets_ipc::EventFilter::Window]
        ));
    }

    #[test]
    fn layout_actions_are_typed_and_have_conservative_defaults() {
        let layout = parse([OsString::from("layout"), OsString::from("grid")].into_iter())
            .expect("layout action should parse");
        assert!(matches!(
            layout.request.request,
            RequestKind::Action(Action::SetLayout(LayoutKind::Grid))
        ));

        let cycle = parse([OsString::from("cycle-layout")].into_iter())
            .expect("cycle layout action should parse");
        assert!(matches!(
            cycle.request.request,
            RequestKind::Action(Action::CycleLayout(CycleDirection::Next))
        ));

        let reset = parse([OsString::from("reset-layout"), OsString::from("all")].into_iter())
            .expect("reset layout action should parse");
        assert!(matches!(
            reset.request.request,
            RequestKind::Action(Action::ResetLayout(LayoutResetScope::All))
        ));

        let resize = parse(
            [
                OsString::from("resize"),
                OsString::from("vertical"),
                OsString::from("shrink"),
            ]
            .into_iter(),
        )
        .expect("resize action should parse");
        assert!(matches!(
            resize.request.request,
            RequestKind::Action(Action::ResizeFocused(FocusedResize {
                axis: ResizeAxis::Vertical,
                direction: ResizeDirection::Shrink,
            }))
        ));
    }

    #[test]
    fn targeted_window_actions_require_stable_ids_and_explicit_state() {
        let focus = parse([OsString::from("focus-window"), OsString::from("42")].into_iter())
            .expect("targeted focus should parse");
        assert!(matches!(
            focus.request.request,
            RequestKind::Action(Action::FocusWindow(WindowId(42)))
        ));

        let moved = parse(
            [
                OsString::from("move-window-to-workspace"),
                OsString::from("42"),
                OsString::from("3"),
            ]
            .into_iter(),
        )
        .expect("targeted workspace move should parse");
        assert!(matches!(
            moved.request.request,
            RequestKind::Action(Action::MoveWindowToWorkspace(WindowWorkspace {
                window: WindowId(42),
                workspace: WorkspaceId(3),
                output: None,
            }))
        ));

        let qualified = parse(
            ["move-window-to-workspace", "42", "3", "DP-2"]
                .map(OsString::from)
                .into_iter(),
        )
        .expect("qualified workspace move");
        assert!(matches!(qualified.request.request,
            RequestKind::Action(Action::MoveWindowToWorkspace(WindowWorkspace {
                window: WindowId(42), workspace: WorkspaceId(3), output: Some(sweets_ipc::OutputId(ref output)),
            })) if output == "DP-2"));

        let moved_exact = parse(
            [
                OsString::from("move-window-to-output-id"),
                OsString::from("42"),
                OsString::from("DP-2"),
            ]
            .into_iter(),
        )
        .expect("targeted output ID move should parse");
        assert!(matches!(
            moved_exact.request.request,
            RequestKind::Action(Action::MoveWindowToOutputId(WindowOutput {
                window: WindowId(42),
                output: sweets_ipc::OutputId(ref output),
            })) if output == "DP-2"
        ));

        let floating = parse(
            [
                OsString::from("set-window-floating"),
                OsString::from("42"),
                OsString::from("off"),
            ]
            .into_iter(),
        )
        .expect("targeted floating state should parse");
        assert!(matches!(
            floating.request.request,
            RequestKind::Action(Action::SetWindowFloating(WindowFloating {
                window: WindowId(42),
                floating: false,
            }))
        ));

        assert!(parse([OsString::from("close-window"), OsString::from("0")].into_iter()).is_err());
    }

    #[test]
    fn targeted_window_presentation_and_output_actions_are_explicit() {
        let kept = parse(
            [
                OsString::from("move-to-output-keep-number"),
                OsString::from("right"),
            ]
            .into_iter(),
        )
        .expect("number-preserving output move should parse");
        assert!(matches!(
            kept.request.request,
            RequestKind::Action(Action::MoveToOutputKeepNumber(sweets_ipc::Direction::Right))
        ));
        let moved = parse(
            [
                OsString::from("move-window-to-output"),
                OsString::from("42"),
                OsString::from("right"),
            ]
            .into_iter(),
        )
        .expect("targeted output move should parse");
        assert!(matches!(
            moved.request.request,
            RequestKind::Action(Action::MoveWindowToOutput(WindowDirection {
                window: WindowId(42),
                direction: sweets_ipc::Direction::Right,
            }))
        ));

        let minimized = parse(
            [
                OsString::from("set-window-minimized"),
                OsString::from("42"),
                OsString::from("on"),
            ]
            .into_iter(),
        )
        .expect("targeted minimize should parse");
        assert!(matches!(
            minimized.request.request,
            RequestKind::Action(Action::SetWindowMinimized(WindowMinimized {
                window: WindowId(42),
                minimized: true,
            }))
        ));

        let maximized = parse(
            [
                OsString::from("set-window-maximized"),
                OsString::from("42"),
                OsString::from("off"),
            ]
            .into_iter(),
        )
        .expect("targeted maximize should parse");
        assert!(matches!(
            maximized.request.request,
            RequestKind::Action(Action::SetWindowMaximized(WindowMaximized {
                window: WindowId(42),
                maximized: false,
            }))
        ));

        let fullscreen = parse(
            [
                OsString::from("set-window-fullscreen"),
                OsString::from("42"),
                OsString::from("on"),
            ]
            .into_iter(),
        )
        .expect("targeted fullscreen should parse");
        assert!(matches!(
            fullscreen.request.request,
            RequestKind::Action(Action::SetWindowFullscreen(WindowFullscreen {
                window: WindowId(42),
                fullscreen: true,
            }))
        ));
    }
}
