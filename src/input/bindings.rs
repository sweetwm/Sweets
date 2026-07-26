use std::collections::{HashMap, HashSet};

use smithay::{
    backend::input::{KeyState, Keycode},
    input::keyboard::{FilterResult, KeysymHandle, ModifiersState},
};
use sweets_config::{
    BindingAction, BindingKey, BindingModifiers, CycleDirection as ConfigCycleDirection,
    Direction as ConfigDirection, ResizeDirection as ConfigResizeDirection,
};
use tracing::error;

use crate::desktop::{CycleDirection, Direction, ResizeDirection, WorkspaceId};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Action {
    Spawn(sweets_config::DirectCommand),
    Close,
    FocusCycle(CycleDirection),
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
}

impl Action {
    pub(crate) fn log_name(&self) -> &'static str {
        match self {
            Self::Spawn(_) => "spawn",
            Self::Close => "close",
            Self::FocusCycle(_) => "focus-cycle",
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
        }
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

    pub(super) fn filter(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: &ModifiersState,
        keysym: KeysymHandle<'_>,
    ) -> FilterResult<Option<Action>> {
        let active_modifiers =
            (!modifiers.iso_level3_shift && !modifiers.iso_level5_shift).then(|| {
                BindingModifiers::new(
                    modifiers.ctrl,
                    modifiers.shift,
                    modifiers.alt,
                    modifiers.logo,
                )
            });
        self.filter_key(
            keycode,
            key_state,
            active_modifiers,
            keysym
                .raw_latin_sym_or_raw_current_sym()
                .map(|keysym| keysym.raw()),
        )
    }

    fn filter_key(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: Option<BindingModifiers>,
        keysym: Option<u32>,
    ) -> FilterResult<Option<Action>> {
        if key_state == KeyState::Released && self.suppressed_keys.remove(&keycode) {
            return FilterResult::Intercept(None);
        }
        if key_state != KeyState::Pressed {
            return FilterResult::Forward;
        }
        let Some(key) = modifiers
            .zip(keysym)
            .map(|(modifiers, keysym)| BindingKey::new(modifiers, keysym))
        else {
            return FilterResult::Forward;
        };
        let Some(action) = self.bindings.get(&key).cloned() else {
            return FilterResult::Forward;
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
        BindingAction::ToggleFloating => Action::ToggleFloating,
        BindingAction::FocusCycle(direction) => Action::FocusCycle(match direction {
            ConfigCycleDirection::Next => CycleDirection::Next,
            ConfigCycleDirection::Previous => CycleDirection::Previous,
        }),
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

    use super::{Action, ShortcutState};

    #[test]
    fn intercepted_press_suppresses_exactly_one_release() {
        let mut shortcuts = ShortcutState::new(&sweets_config::Config::default());
        let keycode = Keycode::new(24);
        let modifiers = Some(BindingModifiers::new(false, false, false, true));

        assert!(matches!(
            shortcuts.filter_key(keycode, KeyState::Pressed, modifiers, Some(key::KEY_q)),
            FilterResult::Intercept(Some(Action::Close))
        ));
        assert!(matches!(
            shortcuts.filter_key(keycode, KeyState::Released, None, None),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            shortcuts.filter_key(keycode, KeyState::Released, None, None),
            FilterResult::Forward
        ));

        let _ = shortcuts.filter_key(keycode, KeyState::Pressed, modifiers, Some(key::KEY_q));
        shortcuts.replace_bindings(&sweets_config::Config::default());
        assert!(matches!(
            shortcuts.filter_key(keycode, KeyState::Released, None, None),
            FilterResult::Forward
        ));
    }
}
