use std::fmt::Write as _;

use xkbcommon::xkb;

use super::{
    ALT, Binding, BindingAction, BindingModeSet, BindingModifiers, BindingTrigger, CTRL,
    ColumnSide, ColumnTarget, CycleDirection, DEFAULT_BINDING_MODE, Direction, GapsTarget,
    ISO_LEVEL3_SHIFT, ISO_LEVEL5_SHIFT, KeyboardLayoutTarget, LayoutResetScope, MasterCountChange,
    MonitorPower, MonitorPowerTarget, ResizeAxis, ResizeDirection, ResizeMode, SHIFT, SUPER,
    ScrollDirection, StackingToggle, pointer::button_name,
};

impl BindingAction {
    /// the name `sweets.bind` spells this action with
    pub fn name(&self) -> &'static str {
        use ResizeAxis::{Horizontal, Vertical};
        use ResizeDirection::{Grow, Shrink};
        match self {
            Self::GroupToggle => "group_toggle",
            Self::GroupLockToggle => "group_lock_toggle",
            Self::TabBar(crate::TabBarAction::Show) => "tab_bar_show",
            Self::TabBar(crate::TabBarAction::Hide) => "tab_bar_hide",
            Self::TabBar(crate::TabBarAction::Toggle) => "tab_bar_toggle",
            Self::TabBar(crate::TabBarAction::Reset) => "tab_bar_reset",
            Self::GroupLeave => "group_leave",
            Self::GroupJoin(direction) => by_direction(
                *direction,
                [
                    "group_join_left",
                    "group_join_right",
                    "group_join_up",
                    "group_join_down",
                ],
            ),
            Self::Tab(_) => "tab",
            Self::TabMove(_) => "tab_move",
            Self::Actions(_) => "actions",
            Self::Noop => "noop",
            Self::Spawn(_) => "spawn",
            Self::LaunchTerminal => "launch_terminal",
            Self::Close => "close",
            Self::CloseRecentSelection => "close_recent_selection",
            Self::ForceClose => "force_close",
            Self::Quit(_) => "quit",
            Self::ReloadConfig => "reload",
            Self::DismissError => "dismiss_error",
            Self::ShowBindings => "show_bindings",
            Self::HideCursor => "hide_cursor",
            Self::ShowCursor => "show_cursor",
            Self::SetMode(_) => "mode",
            Self::ToggleShortcutsInhibit => "toggle_shortcuts_inhibit",
            Self::ToggleInput(_) => "toggle_input",
            Self::SetKeyboardLayout(_) => "keyboard_layout",
            Self::ToggleFloating => "toggle_floating",
            Self::ToggleAllFloating => "toggle_all_floating",
            Self::ToggleOpenAsFloating => "toggle_open_as_floating",
            Self::RaiseFloating => "raise_floating",
            Self::LowerFloating => "lower_floating",
            Self::ToggleStacking(StackingToggle::Above) => "toggle_above",
            Self::ToggleStacking(StackingToggle::Below) => "toggle_below",
            Self::ToggleOpacity => "toggle_opacity",
            Self::ToggleOverview(_) => "toggle_overview",
            Self::ToggleOverviewHints => "toggle_overview_hints",
            Self::ToggleGamingMode => "toggle_gaming_mode",
            Self::ToggleDebugDamage => "toggle_debug_damage",
            Self::MonitorPower(..) => "monitor_power",
            Self::TogglePin => "toggle_pin",
            Self::Scratchpad { action, .. } => action.name(),
            Self::ToggleSpecialWorkspace { .. } => "special_toggle",
            Self::MoveToSpecialWorkspace(_) => "special_move",
            Self::SelectSpecialWorkspace { action, .. } => match action {
                crate::SpecialViewAction::Next => "special_next",
                crate::SpecialViewAction::Previous => "special_prev",
                crate::SpecialViewAction::All => "special_all",
            },
            Self::SwitchToPreviousWorkspace => "workspace_previous",
            Self::SwitchRelativeWorkspace(CycleDirection::Next) => "workspace_relative_next",
            Self::SwitchRelativeWorkspace(CycleDirection::Previous) => "workspace_relative_prev",
            Self::MoveToRelativeWorkspace(CycleDirection::Next, _) => {
                "workspace_move_relative_next"
            }
            Self::MoveToRelativeWorkspace(CycleDirection::Previous, _) => {
                "workspace_move_relative_prev"
            }
            Self::ToggleFullscreen => "toggle_fullscreen",
            Self::ToggleWindowedFullscreen => "toggle_windowed_fullscreen",
            Self::ToggleMaximize => "toggle_maximize",
            Self::Minimize => "minimize",
            Self::RestoreMinimized => "restore_minimized",
            Self::FocusCycle(CycleDirection::Next) => "focus_next",
            Self::FocusCycle(CycleDirection::Previous) => "focus_prev",
            Self::FocusLast(_) => "focus_last",
            Self::FocusWindowMode(mode) => mode.action_name(),
            Self::RecentWindows {
                direction: CycleDirection::Next,
                ..
            } => "recent_next",
            Self::RecentWindows {
                direction: CycleDirection::Previous,
                ..
            } => "recent_previous",
            Self::FocusUrgent(_) => "focus_urgent",
            Self::FocusWindow { .. } => "focus_window",
            Self::SwapWithMaster => "swap_with_master",
            Self::RotateStack(CycleDirection::Next) => "rotate_next",
            Self::RotateStack(CycleDirection::Previous) => "rotate_prev",
            Self::MoveCycle(CycleDirection::Next) => "move_next",
            Self::MoveCycle(CycleDirection::Previous) => "move_prev",
            Self::FocusMaster => "focus_master",
            Self::CenterWindow => "center_window",
            Self::CenterVisibleColumns => "center_visible_columns",
            Self::SetFloatingGeometry(_) => "set_floating_geometry",
            Self::ConsumeOrExpel(ColumnSide::Left) => "consume_or_expel_left",
            Self::ConsumeOrExpel(ColumnSide::Right) => "consume_or_expel_right",
            Self::MoveColumn(ColumnSide::Left) => "move_column_left",
            Self::MoveColumn(ColumnSide::Right) => "move_column_right",
            Self::MoveColumnTo(ColumnTarget::First) => "move_column_first",
            Self::MoveColumnTo(ColumnTarget::Last) => "move_column_last",
            Self::MoveColumnTo(ColumnTarget::Position(_)) => "move_column_to",
            Self::FocusColumn(ColumnTarget::First) => "focus_column_first",
            Self::FocusColumn(ColumnTarget::Last) => "focus_column_last",
            Self::FocusColumn(ColumnTarget::Position(_)) => "focus_column",
            Self::StripStep(_) => "strip_step",
            Self::CycleMemberSize(CycleDirection::Next) => "cycle_member_size",
            Self::CycleMemberSize(CycleDirection::Previous) => "cycle_member_size_reverse",
            Self::ResetMemberSize => "reset_member_size",
            Self::SetColumnWidth(_) => "set_column_width",
            Self::CycleColumnWidth(CycleDirection::Next) => "cycle_column_width",
            Self::CycleColumnWidth(CycleDirection::Previous) => "cycle_column_width_reverse",
            Self::ToggleFullWidth => "toggle_full_width",
            Self::ExpandColumn => "expand_column",
            Self::CycleLayout(CycleDirection::Next) => "cycle_layout",
            Self::CycleLayout(CycleDirection::Previous) => "cycle_layout_reverse",
            Self::ResetLayout(LayoutResetScope::Current) => "reset_layout",
            Self::ResetLayout(LayoutResetScope::All) => "reset_all_layouts",
            Self::ChangeGaps {
                direction: Grow, ..
            } => "gaps_grow",
            Self::ChangeGaps {
                direction: Shrink, ..
            } => "gaps_shrink",
            Self::ToggleGaps => "toggle_gaps",
            Self::CycleMasterPosition(CycleDirection::Next) => "cycle_master_position",
            Self::CycleMasterPosition(CycleDirection::Previous) => "cycle_master_position_reverse",
            Self::ChangeMasterCount(MasterCountChange::Add) => "add_master",
            Self::ChangeMasterCount(MasterCountChange::Remove) => "remove_master",
            Self::SetLayout(_) => "layout",
            Self::FocusDirection(direction) => by_direction(
                *direction,
                ["focus_left", "focus_right", "focus_up", "focus_down"],
            ),
            Self::FocusOrWorkspace(direction) => by_direction(
                *direction,
                [
                    "focus_or_workspace_left",
                    "focus_or_workspace_right",
                    "focus_or_workspace_up",
                    "focus_or_workspace_down",
                ],
            ),
            Self::FocusOutputTarget(_) => "focus_output",
            Self::MoveToOutputTarget(_) => "move_output",
            Self::FocusOutput(direction) => by_direction(
                *direction,
                [
                    "focus_output_left",
                    "focus_output_right",
                    "focus_output_up",
                    "focus_output_down",
                ],
            ),
            Self::FocusOutputCycle(CycleDirection::Next) => "focus_output_next",
            Self::FocusOutputCycle(CycleDirection::Previous) => "focus_output_prev",
            Self::SwapWorkspaceOutput(direction) => by_direction(
                *direction,
                [
                    "workspace_swap_output_left",
                    "workspace_swap_output_right",
                    "workspace_swap_output_up",
                    "workspace_swap_output_down",
                ],
            ),
            Self::SwapWorkspaceOutputCycle(CycleDirection::Next) => "workspace_swap_output_next",
            Self::SwapWorkspaceOutputCycle(CycleDirection::Previous) => {
                "workspace_swap_output_prev"
            }
            Self::MoveDirection(direction) => by_direction(
                *direction,
                ["move_left", "move_right", "move_up", "move_down"],
            ),
            Self::MoveOrWorkspace(direction, _) => by_direction(
                *direction,
                [
                    "move_or_workspace_left",
                    "move_or_workspace_right",
                    "move_or_workspace_up",
                    "move_or_workspace_down",
                ],
            ),
            Self::MoveToOutput(direction) => by_direction(
                *direction,
                [
                    "move_output_left",
                    "move_output_right",
                    "move_output_up",
                    "move_output_down",
                ],
            ),
            Self::MoveToOutputCycle(CycleDirection::Next) => "move_output_next",
            Self::MoveToOutputCycle(CycleDirection::Previous) => "move_output_prev",
            Self::MoveColumnToOutput(target) => match target {
                super::ColumnOutputTarget::Direction(direction) => by_direction(
                    *direction,
                    [
                        "move_column_output_left",
                        "move_column_output_right",
                        "move_column_output_up",
                        "move_column_output_down",
                    ],
                ),
                super::ColumnOutputTarget::Cycle(CycleDirection::Next) => "move_column_output_next",
                super::ColumnOutputTarget::Cycle(CycleDirection::Previous) => {
                    "move_column_output_prev"
                }
                super::ColumnOutputTarget::Monitor(_) => "move_column_output",
            },
            Self::MoveToOutputKeepNumber(direction) => by_direction(
                *direction,
                [
                    "move_output_keep_number_left",
                    "move_output_keep_number_right",
                    "move_output_keep_number_up",
                    "move_output_keep_number_down",
                ],
            ),
            Self::MoveToOutputCycleKeepNumber(CycleDirection::Next) => {
                "move_output_keep_number_next"
            }
            Self::MoveToOutputCycleKeepNumber(CycleDirection::Previous) => {
                "move_output_keep_number_prev"
            }
            Self::SwitchWorkspace { .. } => "workspace",
            Self::SwitchToEmptyWorkspace => "workspace_empty",
            Self::MoveToWorkspace(..) => "workspace_move",
            Self::MoveColumnToWorkspace(..) => "workspace_move_column",
            Self::MoveToEmptyWorkspace(_) => "workspace_move_empty",
            Self::ResizeFocused { axis, direction } => match (axis, direction) {
                (Horizontal, Grow) => "resize_grow",
                (Horizontal, Shrink) => "resize_shrink",
                (Vertical, Grow) => "resize_grow_vertical",
                (Vertical, Shrink) => "resize_shrink_vertical",
            },
            Self::MoveFloating(direction) | Self::MoveFloatingToEdge(direction) => by_direction(
                *direction,
                [
                    "move_floating_left",
                    "move_floating_right",
                    "move_floating_up",
                    "move_floating_down",
                ],
            ),
            Self::GrowFloatingToEdge(direction) => by_direction(
                *direction,
                [
                    "grow_floating_left",
                    "grow_floating_right",
                    "grow_floating_up",
                    "grow_floating_down",
                ],
            ),
            Self::ResizeFloating { axis, direction } => match (axis, direction) {
                (Horizontal, Grow) => "resize_floating_grow",
                (Horizontal, Shrink) => "resize_floating_shrink",
                (Vertical, Grow) => "resize_floating_grow_vertical",
                (Vertical, Shrink) => "resize_floating_shrink_vertical",
            },
            Self::MoveWindow => "move_window",
            Self::PanStrip => "pan_strip",
            Self::ResizeWindow { .. } => "resize_window",
        }
    }

    pub fn argument_text(&self, modes: &[BindingModeSet]) -> Option<String> {
        match self {
            Self::Actions(actions) => Some(
                actions
                    .iter()
                    .map(|action| match action.argument_text(modes) {
                        Some(argument) => format!("{} {argument}", action.name()),
                        None => action.name().to_owned(),
                    })
                    .collect::<Vec<_>>()
                    .join(" → "),
            ),
            Self::ResizeWindow { keep_aspect, mode } => {
                if *mode == ResizeMode::default() {
                    keep_aspect.then(|| "keep_aspect".to_owned())
                } else if *keep_aspect {
                    Some(format!("{}, keep_aspect", mode.name()))
                } else {
                    Some(mode.name().to_owned())
                }
            }
            Self::SetFloatingGeometry(preset) => Some(preset.describe()),
            Self::SetColumnWidth(width) => Some(match width {
                crate::ColumnWidth::Fixed(pixels) => pixels.to_string(),
                crate::ColumnWidth::Proportion(basis) => (f64::from(*basis)
                    / f64::from(crate::ColumnWidth::PROPORTION_DENOMINATOR))
                .to_string(),
            }),
            Self::MoveFloatingToEdge(_) | Self::GrowFloatingToEdge(_) => Some("edge".to_owned()),
            Self::Quit(super::QuitMode::Now) => Some("now".to_owned()),
            Self::Quit(super::QuitMode::CloseWindows) => Some("close_windows".to_owned()),
            Self::Spawn(command) => Some(without_control(&command.argv().join(" "))),
            Self::FocusWindow { matcher, .. } => Some(without_control(&matcher_text(matcher))),
            Self::FocusUrgent(super::FocusUrgentFallback::Last) => Some("or_last".to_owned()),
            Self::ToggleOverview(Some(style)) => Some(style.name().to_owned()),
            Self::SwitchWorkspace { number, .. }
            | Self::MoveToWorkspace(number, _)
            | Self::MoveColumnToWorkspace(number, _) => Some(number.to_string()),
            Self::MoveColumnTo(ColumnTarget::Position(position))
            | Self::FocusColumn(ColumnTarget::Position(position)) => Some(position.to_string()),
            Self::Tab(crate::TabSelection::Index(index)) => Some(index.to_string()),
            Self::Tab(crate::TabSelection::Cycle(direction))
            | Self::TabMove(direction)
            | Self::StripStep(direction) => Some(
                match direction {
                    CycleDirection::Next => "next",
                    CycleDirection::Previous => "prev",
                }
                .to_owned(),
            ),
            Self::SetLayout(layout) => Some(layout.name().to_owned()),
            Self::FocusOutputTarget(selector)
            | Self::MoveToOutputTarget(selector)
            | Self::MoveColumnToOutput(super::ColumnOutputTarget::Monitor(selector)) => {
                Some(without_control(&crate::output::describe(selector)))
            }
            Self::ToggleInput(selector) => Some(without_control(selector.as_str())),
            Self::SetKeyboardLayout(target) => Some(match target {
                KeyboardLayoutTarget::Cycle(CycleDirection::Next) => "next".to_owned(),
                KeyboardLayoutTarget::Cycle(CycleDirection::Previous) => "prev".to_owned(),
                KeyboardLayoutTarget::Index(index) => index.to_string(),
            }),
            Self::MonitorPower(power, target) => {
                let power = match power {
                    MonitorPower::On => "on",
                    MonitorPower::Off => "off",
                    MonitorPower::Toggle => "toggle",
                };
                Some(match target {
                    MonitorPowerTarget::Selected => power.to_owned(),
                    MonitorPowerTarget::All => format!("{power}, all"),
                    MonitorPowerTarget::Output(selector) => {
                        format!(
                            "{power}, {}",
                            without_control(&crate::output::describe(selector))
                        )
                    }
                })
            }
            Self::RecentWindows { selection, .. } | Self::FocusLast(Some(selection)) => {
                let scope = match selection.scope {
                    super::RecentWindowsScope::Workspace => "workspace",
                    super::RecentWindowsScope::Monitor => "monitor",
                    super::RecentWindowsScope::All => "all",
                };
                Some(match selection.filter {
                    super::RecentWindowsFilter::None => scope.to_owned(),
                    super::RecentWindowsFilter::AppId => format!("{scope}, app_id"),
                })
            }
            Self::ChangeGaps { target, .. } => Some(
                match target {
                    GapsTarget::Inner => "inner",
                    GapsTarget::Outer => "outer",
                }
                .to_owned(),
            ),
            Self::ToggleSpecialWorkspace { name, .. }
            | Self::SelectSpecialWorkspace { name, .. }
            | Self::MoveToSpecialWorkspace(name) => Some(name.as_str().to_owned()),
            Self::SetMode(index) => Some(
                index
                    .named_position()
                    .and_then(|position| modes.get(position))
                    .map_or(DEFAULT_BINDING_MODE, |mode| mode.name().as_str())
                    .to_owned(),
            ),
            _ => None,
        }
    }
}

impl Binding {
    /// trigger label displayed to the user, including a release gesture
    pub fn display_trigger_text(&self) -> String {
        let trigger = self.trigger_text();
        let trigger = if self.context() == super::BindingContext::Desktop {
            format!("{trigger} (desktop)")
        } else {
            trigger
        };
        let trigger = if self.layout_dependent() {
            format!("{trigger} (active layout)")
        } else {
            trigger
        };
        if self.on_release() {
            format!("{trigger} (release)")
        } else {
            trigger
        }
    }

    /// the trigger spelled the way `sweets.bind` accepts it, with `MOD`
    /// resolved to the modifier it stands for
    pub fn trigger_text(&self) -> String {
        let mut text = String::new();
        for (index, trigger) in self.sequence.iter().enumerate() {
            if index > 0 {
                text.push(' ');
            }
            write_trigger(&mut text, *trigger);
        }
        text
    }
}

fn write_trigger(text: &mut String, trigger: BindingTrigger) {
    match trigger {
        BindingTrigger::Key(key) => {
            let (modifiers, keysym) = key.parts();
            write_modifiers(text, modifiers);
            let name = xkb::keysym_get_name(xkb::Keysym::new(keysym));
            if name.is_empty() {
                let _ = write!(text, "0x{keysym:x}");
            } else {
                text.push_str(&name);
            }
        }
        BindingTrigger::KeyCode(key) => {
            let (modifiers, code) = key.parts();
            write_modifiers(text, modifiers);
            let _ = write!(text, "code:{code}");
        }
        BindingTrigger::Button(button) => {
            let (modifiers, code) = button.parts();
            write_modifiers(text, modifiers);
            match button_name(code) {
                Some(name) => text.push_str(&name.to_ascii_uppercase()),
                None => {
                    let _ = write!(text, "BTN_0x{code:x}");
                }
            }
        }
        BindingTrigger::Scroll(scroll) => {
            write_modifiers(text, scroll.modifiers());
            text.push_str(match scroll.direction() {
                ScrollDirection::Up => "ScrollUp",
                ScrollDirection::Down => "ScrollDown",
                ScrollDirection::Left => "ScrollLeft",
                ScrollDirection::Right => "ScrollRight",
            });
        }
    }
}

fn write_modifiers(text: &mut String, modifiers: BindingModifiers) {
    for (bit, name) in [
        (SUPER, "SUPER"),
        (CTRL, "CTRL"),
        (ALT, "ALT"),
        (SHIFT, "SHIFT"),
        (ISO_LEVEL3_SHIFT, "ALTGR"),
        (ISO_LEVEL5_SHIFT, "ISO_LEVEL5_SHIFT"),
    ] {
        if modifiers.bits() & bit != 0 {
            text.push_str(name);
            text.push('+');
        }
    }
}

/// keeps an argument built from user text safe to draw and to log
fn without_control(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect()
}

/// picks the name for a direction from a left, right, up, down table
fn by_direction(direction: Direction, names: [&'static str; 4]) -> &'static str {
    match direction {
        Direction::Left => names[0],
        Direction::Right => names[1],
        Direction::Up => names[2],
        Direction::Down => names[3],
    }
}

fn matcher_text(matcher: &crate::RuleMatcher) -> String {
    fn clause(clause: &crate::RulePredicates) -> String {
        let mut fields = Vec::new();
        if let Some(backend) = clause.backend() {
            fields.push(format!("backend={}", backend.as_str()));
        }
        for (name, predicate) in [
            ("app_id", clause.app_id()),
            ("instance", clause.instance()),
            ("title", clause.title()),
            ("sandbox_engine", clause.sandbox_engine()),
            ("sandbox_app_id", clause.sandbox_app_id()),
        ] {
            if let Some(predicate) = predicate {
                let case = if predicate.ignore_case() {
                    " (ignore case)"
                } else {
                    ""
                };
                fields.push(format!(
                    "{name} {} {:?}{case}",
                    predicate.predicate().name(),
                    predicate.pattern()
                ));
            }
        }
        fields.join(", ")
    }
    let mut text = clause(matcher.require());
    for exclusion in matcher.exclude() {
        let _ = write!(text, " exclude({})", clause(exclusion));
    }
    text
}
