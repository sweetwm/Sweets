use std::collections::{HashMap, HashSet};

use smithay::{
    backend::input::{KeyState, Keycode},
    input::keyboard::{FilterResult, KeysymHandle, ModifiersState, keysyms},
};
use sweets_config::{
    BindingAction, BindingKey, BindingModifiers, CycleDirection as ConfigCycleDirection,
    Direction as ConfigDirection, LayoutResetScope as ConfigLayoutResetScope,
    ResizeDirection as ConfigResizeDirection,
};
use tracing::error;

use crate::desktop::{CycleDirection, Direction, LayoutResetScope, ResizeDirection, WorkspaceId};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Action {
    ChangeVt(VirtualTerminal),
    Spawn(sweets_config::DirectCommand),
    Close,
    FocusCycle(CycleDirection),
    CycleLayout(CycleDirection),
    ResetLayout(LayoutResetScope),
    CycleMasterPosition(CycleDirection),
    SetLayout(sweets_config::LayoutKind),
    FocusDirection(Direction),
    FocusOutput(Direction),
    MoveDirection(Direction),
    MoveToOutput(Direction),
    MoveToWorkspace(WorkspaceId),
    Quit,
    ReloadConfig,
    ResizeMaster(ResizeDirection),
    SwitchWorkspace(WorkspaceId),
    ToggleFloating,
    ToggleFullscreen,
    ToggleMaximize,
    Minimize,
    RestoreMinimized,
    ToggleShortcutsInhibit,
}

impl Action {
    pub(crate) fn log_name(&self) -> &'static str {
        match self {
            Self::ChangeVt(_) => "change-vt",
            Self::Spawn(_) => "spawn",
            Self::Close => "close",
            Self::FocusCycle(_) => "focus-cycle",
            Self::CycleLayout(_) => "cycle-layout",
            Self::ResetLayout(_) => "reset-layout",
            Self::CycleMasterPosition(_) => "cycle-master-position",
            Self::SetLayout(_) => "set-layout",
            Self::FocusDirection(_) => "focus-direction",
            Self::FocusOutput(_) => "focus-output",
            Self::MoveDirection(_) => "move-direction",
            Self::MoveToOutput(_) => "move-to-output",
            Self::MoveToWorkspace(_) => "move-to-workspace",
            Self::Quit => "quit",
            Self::ReloadConfig => "reload-config",
            Self::ResizeMaster(_) => "resize-master",
            Self::SwitchWorkspace(_) => "switch-workspace",
            Self::ToggleFloating => "toggle-floating",
            Self::ToggleFullscreen => "toggle-fullscreen",
            Self::ToggleMaximize => "toggle-maximize",
            Self::Minimize => "minimize",
            Self::RestoreMinimized => "restore-minimized",
            Self::ToggleShortcutsInhibit => "toggle-shortcuts-inhibit",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct VirtualTerminal(i32);

impl VirtualTerminal {
    fn from_keysym(keysym: u32) -> Option<Self> {
        (keysyms::KEY_XF86Switch_VT_1..=keysyms::KEY_XF86Switch_VT_12)
            .contains(&keysym)
            .then(|| Self((keysym - keysyms::KEY_XF86Switch_VT_1 + 1) as i32))
    }

    pub(crate) fn number(self) -> i32 {
        self.0
    }
}

pub(super) struct ShortcutState {
    bindings: HashMap<BindingKey, Action>,
    suppressed_keys: HashSet<Keycode>,
}

impl ShortcutState {
    pub(super) fn new(config: &sweets_config::Config) -> Self {
        let mut state = Self {
            bindings: HashMap::new(),
            suppressed_keys: HashSet::new(),
        };
        state.replace_bindings(config);
        state
    }

    pub(super) fn replace_bindings(&mut self, config: &sweets_config::Config) {
        self.suppressed_keys.clear();
        self.bindings.clear();
        for binding in config.bindings() {
            let Some(action) = runtime_action(binding.action()) else {
                error!("discarding an internally invalid configured action");
                continue;
            };
            if self.bindings.insert(binding.key(), action).is_some() {
                error!("discarding a duplicate canonical configured binding");
            }
        }
    }

    pub(super) fn clear_suppressed_keys(&mut self) {
        self.suppressed_keys.clear();
    }

    pub(super) fn filter(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: &ModifiersState,
        keysym: KeysymHandle<'_>,
        inhibited: bool,
    ) -> FilterResult<Option<Action>> {
        let virtual_terminal = VirtualTerminal::from_keysym(keysym.modified_sym().raw());
        let active_modifiers =
            (!modifiers.iso_level3_shift && !modifiers.iso_level5_shift).then(|| {
                BindingModifiers::new(
                    modifiers.ctrl,
                    modifiers.shift,
                    modifiers.alt,
                    modifiers.logo,
                )
            });
        let result = self.filter_key(
            keycode,
            key_state,
            active_modifiers,
            keysym
                .raw_latin_sym_or_raw_current_sym()
                .map(|keysym| keysym.raw()),
            virtual_terminal,
        );
        if !inhibited {
            return result;
        }
        self.apply_inhibition(keycode, result)
    }

    fn apply_inhibition(
        &mut self,
        keycode: Keycode,
        result: FilterResult<Option<Action>>,
    ) -> FilterResult<Option<Action>> {
        match result {
            FilterResult::Intercept(Some(
                action @ (Action::ChangeVt(_) | Action::ToggleShortcutsInhibit),
            )) => FilterResult::Intercept(Some(action)),
            FilterResult::Intercept(Some(_)) => {
                self.suppressed_keys.remove(&keycode);
                FilterResult::Forward
            }
            FilterResult::Intercept(None) => FilterResult::Intercept(None),
            FilterResult::Forward => FilterResult::Forward,
        }
    }

    pub(super) fn filter_locked(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        keysym: KeysymHandle<'_>,
    ) -> FilterResult<Option<Action>> {
        self.filter_key(
            keycode,
            key_state,
            None,
            None,
            VirtualTerminal::from_keysym(keysym.modified_sym().raw()),
        )
    }

    fn filter_key(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: Option<BindingModifiers>,
        keysym: Option<u32>,
        virtual_terminal: Option<VirtualTerminal>,
    ) -> FilterResult<Option<Action>> {
        if key_state == KeyState::Released && self.suppressed_keys.remove(&keycode) {
            return FilterResult::Intercept(None);
        }
        if key_state != KeyState::Pressed {
            return FilterResult::Forward;
        }
        let action = if let Some(virtual_terminal) = virtual_terminal {
            Action::ChangeVt(virtual_terminal)
        } else {
            let Some(key) = modifiers
                .zip(keysym)
                .map(|(modifiers, keysym)| BindingKey::new(modifiers, keysym))
            else {
                return FilterResult::Forward;
            };
            let Some(action) = self.bindings.get(&key).cloned() else {
                return FilterResult::Forward;
            };
            action
        };
        self.suppressed_keys.insert(keycode);
        FilterResult::Intercept(Some(action))
    }
}

fn runtime_action(action: &BindingAction) -> Option<Action> {
    let action = match action {
        BindingAction::Spawn(command) => Action::Spawn(command.clone()),
        BindingAction::Close => Action::Close,
        BindingAction::Quit => Action::Quit,
        BindingAction::ReloadConfig => Action::ReloadConfig,
        BindingAction::ToggleShortcutsInhibit => Action::ToggleShortcutsInhibit,
        BindingAction::ToggleFloating => Action::ToggleFloating,
        BindingAction::ToggleFullscreen => Action::ToggleFullscreen,
        BindingAction::ToggleMaximize => Action::ToggleMaximize,
        BindingAction::Minimize => Action::Minimize,
        BindingAction::RestoreMinimized => Action::RestoreMinimized,
        BindingAction::FocusCycle(direction) => Action::FocusCycle(match direction {
            ConfigCycleDirection::Next => CycleDirection::Next,
            ConfigCycleDirection::Previous => CycleDirection::Previous,
        }),
        BindingAction::CycleLayout(direction) => Action::CycleLayout(match direction {
            ConfigCycleDirection::Next => CycleDirection::Next,
            ConfigCycleDirection::Previous => CycleDirection::Previous,
        }),
        BindingAction::ResetLayout(scope) => Action::ResetLayout(match scope {
            ConfigLayoutResetScope::Current => LayoutResetScope::Current,
            ConfigLayoutResetScope::All => LayoutResetScope::All,
        }),
        BindingAction::CycleMasterPosition(direction) => {
            Action::CycleMasterPosition(match direction {
                ConfigCycleDirection::Next => CycleDirection::Next,
                ConfigCycleDirection::Previous => CycleDirection::Previous,
            })
        }
        BindingAction::SetLayout(layout) => Action::SetLayout(*layout),
        BindingAction::FocusDirection(direction) => {
            Action::FocusDirection(runtime_direction(*direction))
        }
        BindingAction::FocusOutput(direction) => Action::FocusOutput(runtime_direction(*direction)),
        BindingAction::MoveDirection(direction) => {
            Action::MoveDirection(runtime_direction(*direction))
        }
        BindingAction::MoveToOutput(direction) => {
            Action::MoveToOutput(runtime_direction(*direction))
        }
        BindingAction::SwitchWorkspace(number) => {
            Action::SwitchWorkspace(WorkspaceId::from_number(*number)?)
        }
        BindingAction::MoveToWorkspace(number) => {
            Action::MoveToWorkspace(WorkspaceId::from_number(*number)?)
        }
        BindingAction::ResizeMaster(direction) => Action::ResizeMaster(match direction {
            ConfigResizeDirection::Grow => ResizeDirection::Grow,
            ConfigResizeDirection::Shrink => ResizeDirection::Shrink,
        }),
    };
    Some(action)
}

fn runtime_direction(direction: ConfigDirection) -> Direction {
    match direction {
        ConfigDirection::Left => Direction::Left,
        ConfigDirection::Right => Direction::Right,
        ConfigDirection::Up => Direction::Up,
        ConfigDirection::Down => Direction::Down,
    }
}

#[cfg(test)]
mod tests {
    use smithay::{
        backend::input::{KeyState, Keycode},
        input::keyboard::{FilterResult, keysyms as key},
    };
    use sweets_config::BindingModifiers;

    use super::{Action, ShortcutState, VirtualTerminal};

    #[test]
    fn intercepted_press_suppresses_exactly_one_release() {
        let mut shortcuts = ShortcutState::new(&sweets_config::Config::default());
        let keycode = Keycode::new(24);
        let modifiers = Some(BindingModifiers::new(false, false, false, true));

        assert!(matches!(
            shortcuts.filter_key(
                keycode,
                KeyState::Pressed,
                modifiers,
                Some(key::KEY_q),
                None,
            ),
            FilterResult::Intercept(Some(Action::Close))
        ));
        assert!(matches!(
            shortcuts.filter_key(keycode, KeyState::Released, None, None, None),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            shortcuts.filter_key(keycode, KeyState::Released, None, None, None),
            FilterResult::Forward
        ));

        let _ = shortcuts.filter_key(
            keycode,
            KeyState::Pressed,
            modifiers,
            Some(key::KEY_q),
            None,
        );
        shortcuts.replace_bindings(&sweets_config::Config::default());
        assert!(matches!(
            shortcuts.filter_key(keycode, KeyState::Released, None, None, None),
            FilterResult::Forward
        ));
    }

    #[test]
    fn virtual_terminal_keysyms_are_bounded_and_reserved() {
        assert_eq!(
            VirtualTerminal::from_keysym(key::KEY_XF86Switch_VT_1).map(VirtualTerminal::number),
            Some(1)
        );
        assert_eq!(
            VirtualTerminal::from_keysym(key::KEY_XF86Switch_VT_12).map(VirtualTerminal::number),
            Some(12)
        );
        assert_eq!(
            VirtualTerminal::from_keysym(key::KEY_XF86Switch_VT_1 - 1),
            None
        );
        assert_eq!(
            VirtualTerminal::from_keysym(key::KEY_XF86Switch_VT_12 + 1),
            None
        );

        let mut shortcuts = ShortcutState::new(&sweets_config::Config::default());
        let keycode = Keycode::new(61);
        let configured_close = Some(BindingModifiers::new(false, false, false, true));
        let virtual_terminal =
            VirtualTerminal::from_keysym(key::KEY_XF86Switch_VT_3).expect("bounded test keysym");
        assert!(matches!(
            shortcuts.filter_key(
                keycode,
                KeyState::Pressed,
                configured_close,
                Some(key::KEY_q),
                Some(virtual_terminal),
            ),
            FilterResult::Intercept(Some(Action::ChangeVt(vt))) if vt.number() == 3
        ));
        assert!(matches!(
            shortcuts.filter_key(keycode, KeyState::Released, None, None, None),
            FilterResult::Intercept(None)
        ));
    }

    #[test]
    fn locked_filter_forwards_configured_shortcuts_but_reserves_vt_switching() {
        let mut shortcuts = ShortcutState::new(&sweets_config::Config::default());
        let keycode = Keycode::new(24);

        assert!(matches!(
            shortcuts.filter_key(keycode, KeyState::Pressed, None, None, None),
            FilterResult::Forward
        ));

        let virtual_terminal =
            VirtualTerminal::from_keysym(key::KEY_XF86Switch_VT_2).expect("bounded test keysym");
        assert!(matches!(
            shortcuts.filter_key(
                keycode,
                KeyState::Pressed,
                None,
                None,
                Some(virtual_terminal),
            ),
            FilterResult::Intercept(Some(Action::ChangeVt(vt))) if vt.number() == 2
        ));
        assert!(matches!(
            shortcuts.filter_key(keycode, KeyState::Released, None, None, None),
            FilterResult::Intercept(None)
        ));
    }

    #[test]
    fn inhibition_forwards_bindings_but_preserves_escape_and_balanced_releases() {
        let mut shortcuts = ShortcutState::new(&sweets_config::Config::default());
        let modifiers = Some(BindingModifiers::new(false, false, false, true));
        let close_key = Keycode::new(24);
        let close = shortcuts.filter_key(
            close_key,
            KeyState::Pressed,
            modifiers,
            Some(key::KEY_q),
            None,
        );
        assert!(matches!(
            shortcuts.apply_inhibition(close_key, close),
            FilterResult::Forward
        ));
        assert!(matches!(
            shortcuts.filter_key(close_key, KeyState::Released, None, None, None),
            FilterResult::Forward
        ));

        let escape_key = Keycode::new(9);
        let escape = shortcuts.filter_key(
            escape_key,
            KeyState::Pressed,
            modifiers,
            Some(key::KEY_Escape),
            None,
        );
        assert!(matches!(
            shortcuts.apply_inhibition(escape_key, escape),
            FilterResult::Intercept(Some(Action::ToggleShortcutsInhibit))
        ));
        let release = shortcuts.filter_key(escape_key, KeyState::Released, None, None, None);
        assert!(matches!(
            shortcuts.apply_inhibition(escape_key, release),
            FilterResult::Intercept(None)
        ));
    }
}
