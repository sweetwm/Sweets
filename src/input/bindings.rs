use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use smithay::{
    backend::input::{KeyState, Keycode},
    input::keyboard::{FilterResult, KeysymHandle, ModifiersState, keysyms},
};
use sweets_config::{
    BindingAction, BindingKey, BindingModifiers, CycleDirection as ConfigCycleDirection,
    Direction as ConfigDirection, LayoutResetScope as ConfigLayoutResetScope,
    ResizeAxis as ConfigResizeAxis, ResizeDirection as ConfigResizeDirection,
};
use tracing::error;

use crate::desktop::{
    CycleDirection, Direction, LayoutResetScope, ResizeAxis, ResizeDirection, WorkspaceId,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Action {
    ChangeVt(VirtualTerminal),
    Spawn(sweets_config::DirectCommand),
    Close,
    FocusCycle(CycleDirection),
    FocusLast,
    FocusUrgent,
    SwapWithMaster,
    CenterWindow,
    MoveFloating(Direction),
    ResizeFloating(ResizeAxis, ResizeDirection),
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
    DismissError,
    ResizeFocused(ResizeAxis, ResizeDirection),
    SwitchWorkspace(WorkspaceId),
    ToggleFloating,
    ToggleSpecialWorkspace,
    MoveToSpecialWorkspace,
    SwitchToPreviousWorkspace,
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
            Self::FocusLast => "focus-last",
            Self::FocusUrgent => "focus-urgent",
            Self::SwapWithMaster => "swap-with-master",
            Self::CenterWindow => "center-window",
            Self::MoveFloating(_) => "move-floating",
            Self::ResizeFloating(_, _) => "resize-floating",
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
            Self::DismissError => "dismiss-error",
            Self::ResizeFocused(_, _) => "resize-focused",
            Self::SwitchWorkspace(_) => "switch-workspace",
            Self::ToggleFloating => "toggle-floating",
            Self::ToggleSpecialWorkspace => "special-toggle",
            Self::SwitchToPreviousWorkspace => "workspace-previous",
            Self::MoveToSpecialWorkspace => "special-move",
            Self::ToggleFullscreen => "toggle-fullscreen",
            Self::ToggleMaximize => "toggle-maximize",
            Self::Minimize => "minimize",
            Self::RestoreMinimized => "restore-minimized",
            Self::ToggleShortcutsInhibit => "toggle-shortcuts-inhibit",
        }
    }
}

/// Whether a dispatched action may run while the session is locked
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LockAuthority {
    Deny,
    Allow,
}

/// One matched action together with the authority it was matched under
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DispatchedAction {
    pub(crate) action: Action,
    pub(crate) lock_authority: LockAuthority,
}

impl DispatchedAction {
    fn denied(action: Action) -> Self {
        Self {
            action,
            lock_authority: LockAuthority::Deny,
        }
    }

    fn allowed(action: Action) -> Self {
        Self {
            action,
            lock_authority: LockAuthority::Allow,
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
    nodes: Vec<ShortcutNode>,
    pending: Option<PendingSequence>,
    suppressed_keys: HashSet<Keycode>,
}

#[derive(Default)]
struct ShortcutNode {
    children: HashMap<BindingKey, usize>,
    action: Option<Action>,
    allows_inhibited: bool,
    allows_when_locked: bool,
}

#[derive(Clone, Copy)]
struct PendingSequence {
    node: usize,
    deadline: Instant,
}

struct ShortcutEvent {
    keycode: Keycode,
    state: KeyState,
    modifiers: Option<BindingModifiers>,
    keysym: Option<u32>,
    virtual_terminal: Option<VirtualTerminal>,
    locked: bool,
}

const KEY_SEQUENCE_TIMEOUT: Duration = Duration::from_secs(1);

impl ShortcutState {
    pub(super) fn new(config: &sweets_config::Config) -> Self {
        let mut state = Self {
            nodes: Vec::new(),
            pending: None,
            suppressed_keys: HashSet::new(),
        };
        state.replace_bindings(config);
        state
    }

    pub(super) fn replace_bindings(&mut self, config: &sweets_config::Config) {
        self.pending = None;
        self.nodes.clear();
        self.nodes.push(ShortcutNode::default());
        for binding in config.bindings() {
            let Some(action) = runtime_action(binding.action()) else {
                error!("discarding an internally invalid configured action");
                continue;
            };
            let allows_inhibited = matches!(action, Action::ToggleShortcutsInhibit);
            let allows_when_locked = binding.allows_when_locked();
            let mut node = 0;
            let mut path = vec![0];
            for key in binding.sequence() {
                let child = if let Some(child) = self.nodes[node].children.get(key) {
                    *child
                } else {
                    let child = self.nodes.len();
                    self.nodes.push(ShortcutNode::default());
                    self.nodes[node].children.insert(*key, child);
                    child
                };
                node = child;
                path.push(node);
            }
            if self.nodes[node].action.replace(action).is_some() {
                error!("discarding a duplicate canonical configured binding");
            }
            if allows_inhibited {
                for node in path {
                    self.nodes[node].allows_inhibited = true;
                }
            }
            // Only the leaf is marked
            self.nodes[node].allows_when_locked = allows_when_locked;
        }
    }

    pub(super) fn clear_suppressed_keys(&mut self) {
        self.pending = None;
        self.suppressed_keys.clear();
    }

    pub(super) fn cancel_pending_sequence(&mut self) {
        self.pending = None;
    }

    pub(super) fn filter(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: &ModifiersState,
        keysym: KeysymHandle<'_>,
        inhibited: bool,
    ) -> FilterResult<Option<DispatchedAction>> {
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
        self.filter_key(
            ShortcutEvent {
                keycode,
                state: key_state,
                modifiers: active_modifiers,
                keysym: keysym
                    .raw_latin_sym_or_raw_current_sym()
                    .map(|keysym| keysym.raw()),
                virtual_terminal,
                locked: false,
            },
            inhibited,
            Instant::now(),
        )
    }

    /// Resolves one key press against the bindings the lock screen permits
    pub(super) fn filter_locked(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: &ModifiersState,
        keysym: KeysymHandle<'_>,
    ) -> FilterResult<Option<DispatchedAction>> {
        self.pending = None;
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
            ShortcutEvent {
                keycode,
                state: key_state,
                modifiers: active_modifiers,
                keysym: keysym
                    .raw_latin_sym_or_raw_current_sym()
                    .map(|keysym| keysym.raw()),
                virtual_terminal: VirtualTerminal::from_keysym(keysym.modified_sym().raw()),
                locked: true,
            },
            false,
            Instant::now(),
        )
    }

    fn filter_key(
        &mut self,
        event: ShortcutEvent,
        inhibited: bool,
        now: Instant,
    ) -> FilterResult<Option<DispatchedAction>> {
        if event.state == KeyState::Released && self.suppressed_keys.remove(&event.keycode) {
            return FilterResult::Intercept(None);
        }
        if event.state != KeyState::Pressed {
            return FilterResult::Forward;
        }
        if let Some(virtual_terminal) = event.virtual_terminal {
            self.pending = None;
            self.suppressed_keys.insert(event.keycode);
            return FilterResult::Intercept(Some(DispatchedAction::allowed(Action::ChangeVt(
                virtual_terminal,
            ))));
        }

        if self.pending.is_some_and(|pending| now >= pending.deadline) {
            self.pending = None;
        }
        if inhibited
            && self
                .pending
                .is_some_and(|pending| !self.nodes[pending.node].allows_inhibited)
        {
            self.pending = None;
        }

        let starting_node = self.pending.map_or(0, |pending| pending.node);
        let Some(key) = event
            .modifiers
            .zip(event.keysym)
            .map(|(modifiers, keysym)| BindingKey::new(modifiers, keysym))
        else {
            return self.consume_mismatch(event.keycode, starting_node);
        };
        let Some(child) = self.nodes[starting_node].children.get(&key).copied() else {
            return self.consume_mismatch(event.keycode, starting_node);
        };
        if inhibited && !self.nodes[child].allows_inhibited {
            return self.consume_mismatch(event.keycode, starting_node);
        }
        if event.locked && !self.nodes[child].allows_when_locked {
            return self.consume_mismatch(event.keycode, starting_node);
        }

        if let Some(action) = self.nodes[child].action.clone() {
            self.pending = None;
            self.suppressed_keys.insert(event.keycode);
            let dispatched = if event.locked {
                DispatchedAction::allowed(action)
            } else {
                DispatchedAction::denied(action)
            };
            return FilterResult::Intercept(Some(dispatched));
        }
        if self.nodes[child].children.is_empty() {
            error!("discarding an internally incomplete configured key sequence");
            return self.consume_mismatch(event.keycode, starting_node);
        }

        self.pending = Some(PendingSequence {
            node: child,
            deadline: now + KEY_SEQUENCE_TIMEOUT,
        });
        self.suppressed_keys.insert(event.keycode);
        FilterResult::Intercept(None)
    }

    fn consume_mismatch(
        &mut self,
        keycode: Keycode,
        starting_node: usize,
    ) -> FilterResult<Option<DispatchedAction>> {
        self.pending = None;
        if starting_node == 0 {
            return FilterResult::Forward;
        }
        self.suppressed_keys.insert(keycode);
        FilterResult::Intercept(None)
    }
}

fn runtime_axis(axis: ConfigResizeAxis) -> ResizeAxis {
    match axis {
        ConfigResizeAxis::Horizontal => ResizeAxis::Horizontal,
        ConfigResizeAxis::Vertical => ResizeAxis::Vertical,
    }
}

fn runtime_resize(direction: ConfigResizeDirection) -> ResizeDirection {
    match direction {
        ConfigResizeDirection::Grow => ResizeDirection::Grow,
        ConfigResizeDirection::Shrink => ResizeDirection::Shrink,
    }
}

fn runtime_action(action: &BindingAction) -> Option<Action> {
    let action = match action {
        BindingAction::Spawn(command) => Action::Spawn(command.clone()),
        BindingAction::Close => Action::Close,
        BindingAction::Quit => Action::Quit,
        BindingAction::ReloadConfig => Action::ReloadConfig,
        BindingAction::DismissError => Action::DismissError,
        BindingAction::ToggleShortcutsInhibit => Action::ToggleShortcutsInhibit,
        BindingAction::ToggleFloating => Action::ToggleFloating,
        BindingAction::ToggleSpecialWorkspace => Action::ToggleSpecialWorkspace,
        BindingAction::SwitchToPreviousWorkspace => Action::SwitchToPreviousWorkspace,
        BindingAction::MoveToSpecialWorkspace => Action::MoveToSpecialWorkspace,
        BindingAction::ToggleFullscreen => Action::ToggleFullscreen,
        BindingAction::ToggleMaximize => Action::ToggleMaximize,
        BindingAction::Minimize => Action::Minimize,
        BindingAction::RestoreMinimized => Action::RestoreMinimized,
        BindingAction::FocusLast => Action::FocusLast,
        BindingAction::FocusUrgent => Action::FocusUrgent,
        BindingAction::SwapWithMaster => Action::SwapWithMaster,
        BindingAction::CenterWindow => Action::CenterWindow,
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
        BindingAction::ResizeFocused { axis, direction } => {
            Action::ResizeFocused(runtime_axis(*axis), runtime_resize(*direction))
        }
        BindingAction::MoveFloating(direction) => {
            Action::MoveFloating(runtime_direction(*direction))
        }
        BindingAction::ResizeFloating { axis, direction } => {
            Action::ResizeFloating(runtime_axis(*axis), runtime_resize(*direction))
        }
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
    use std::{path::Path, time::Instant};

    use smithay::{
        backend::input::{KeyState, Keycode},
        input::keyboard::{FilterResult, keysyms as key},
    };
    use sweets_config::BindingModifiers;

    use super::{
        Action, DispatchedAction, KEY_SEQUENCE_TIMEOUT, LockAuthority, ShortcutEvent,
        ShortcutState, VirtualTerminal,
    };

    fn chord_config() -> sweets_config::Config {
        sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"
                sweets.bind("MOD+b f", "spawn", { "firefox" })
                sweets.bind("MOD+b c", "spawn", { "chromium" })
                sweets.bind("MOD+x Escape", "toggle_shortcuts_inhibit")
            "#,
        )
        .expect("test chord configuration should load")
    }

    #[allow(clippy::too_many_arguments)]
    fn filter_at(
        shortcuts: &mut ShortcutState,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: Option<BindingModifiers>,
        keysym: Option<u32>,
        virtual_terminal: Option<VirtualTerminal>,
        inhibited: bool,
        now: Instant,
    ) -> FilterResult<Option<Action>> {
        match dispatch_at(
            shortcuts,
            keycode,
            key_state,
            modifiers,
            keysym,
            virtual_terminal,
            inhibited,
            false,
            now,
        ) {
            FilterResult::Forward => FilterResult::Forward,
            FilterResult::Intercept(dispatched) => {
                FilterResult::Intercept(dispatched.map(|dispatched| dispatched.action))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_at(
        shortcuts: &mut ShortcutState,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: Option<BindingModifiers>,
        keysym: Option<u32>,
        virtual_terminal: Option<VirtualTerminal>,
        inhibited: bool,
        locked: bool,
        now: Instant,
    ) -> FilterResult<Option<DispatchedAction>> {
        shortcuts.filter_key(
            ShortcutEvent {
                keycode,
                state: key_state,
                modifiers,
                keysym,
                virtual_terminal,
                locked,
            },
            inhibited,
            now,
        )
    }

    #[test]
    fn intercepted_press_suppresses_exactly_one_release() {
        let mut shortcuts = ShortcutState::new(&sweets_config::Config::default());
        let keycode = Keycode::new(24);
        let modifiers = Some(BindingModifiers::new(false, false, false, true));
        let now = Instant::now();

        assert!(matches!(
            filter_at(
                &mut shortcuts,
                keycode,
                KeyState::Pressed,
                modifiers,
                Some(key::KEY_q),
                None,
                false,
                now,
            ),
            FilterResult::Intercept(Some(Action::Close))
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                keycode,
                KeyState::Released,
                None,
                None,
                None,
                false,
                now,
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                keycode,
                KeyState::Released,
                None,
                None,
                None,
                false,
                now,
            ),
            FilterResult::Forward
        ));

        let _ = filter_at(
            &mut shortcuts,
            keycode,
            KeyState::Pressed,
            modifiers,
            Some(key::KEY_q),
            None,
            false,
            now,
        );
        shortcuts.replace_bindings(&sweets_config::Config::default());
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                keycode,
                KeyState::Released,
                None,
                None,
                None,
                false,
                now,
            ),
            FilterResult::Intercept(None)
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
        let now = Instant::now();
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                keycode,
                KeyState::Pressed,
                configured_close,
                Some(key::KEY_q),
                Some(virtual_terminal),
                false,
                now,
            ),
            FilterResult::Intercept(Some(Action::ChangeVt(vt))) if vt.number() == 3
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                keycode,
                KeyState::Released,
                None,
                None,
                None,
                false,
                now,
            ),
            FilterResult::Intercept(None)
        ));
    }

    #[test]
    fn locked_filter_forwards_configured_shortcuts_but_reserves_vt_switching() {
        let mut shortcuts = ShortcutState::new(&sweets_config::Config::default());
        let keycode = Keycode::new(24);
        let now = Instant::now();
        let no_modifiers = BindingModifiers::new(false, false, false, false);
        let mod_only = BindingModifiers::new(false, false, false, true);

        // An emergency binding is not opted in, so the lock client still
        // receives the key rather than the compositor consuming it
        assert!(matches!(
            dispatch_at(
                &mut shortcuts,
                keycode,
                KeyState::Pressed,
                Some(mod_only),
                Some(key::KEY_q),
                None,
                false,
                true,
                now,
            ),
            FilterResult::Forward
        ));

        // An unbound key is forwarded for the same reason: a password must
        // reach the lock screen
        assert!(matches!(
            dispatch_at(
                &mut shortcuts,
                keycode,
                KeyState::Pressed,
                Some(no_modifiers),
                Some(key::KEY_a),
                None,
                false,
                true,
                now,
            ),
            FilterResult::Forward
        ));

        let virtual_terminal =
            VirtualTerminal::from_keysym(key::KEY_XF86Switch_VT_2).expect("bounded test keysym");
        assert!(matches!(
            dispatch_at(
                &mut shortcuts,
                keycode,
                KeyState::Pressed,
                Some(no_modifiers),
                None,
                Some(virtual_terminal),
                false,
                true,
                now,
            ),
            FilterResult::Intercept(Some(DispatchedAction {
                action: Action::ChangeVt(vt),
                lock_authority: LockAuthority::Allow,
            })) if vt.number() == 2
        ));
        assert!(matches!(
            dispatch_at(
                &mut shortcuts,
                keycode,
                KeyState::Released,
                Some(no_modifiers),
                None,
                None,
                false,
                true,
                now,
            ),
            FilterResult::Intercept(None)
        ));
    }

    #[test]
    fn only_an_opted_in_binding_runs_while_the_session_is_locked() {
        let config = sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"
                sweets.bind("F1", "spawn", { "allowed" }, { allow_when_locked = true })
                sweets.bind("F2", "spawn", { "denied" })
            "#,
        )
        .expect("test locked configuration should load");
        let mut shortcuts = ShortcutState::new(&config);
        let allowed_key = Keycode::new(67);
        let denied_key = Keycode::new(68);
        let now = Instant::now();
        let no_modifiers = BindingModifiers::new(false, false, false, false);

        let FilterResult::Intercept(Some(dispatched)) = dispatch_at(
            &mut shortcuts,
            allowed_key,
            KeyState::Pressed,
            Some(no_modifiers),
            Some(key::KEY_F1),
            None,
            false,
            true,
            now,
        ) else {
            panic!("an opted-in binding should run while locked");
        };
        assert_eq!(dispatched.lock_authority, LockAuthority::Allow);
        let Action::Spawn(command) = &dispatched.action else {
            panic!("the opted-in binding should be its spawn");
        };
        assert_eq!(command.argv(), ["allowed"]);

        assert!(matches!(
            dispatch_at(
                &mut shortcuts,
                allowed_key,
                KeyState::Released,
                Some(no_modifiers),
                Some(key::KEY_F1),
                None,
                false,
                true,
                now,
            ),
            FilterResult::Intercept(None)
        ));

        assert!(matches!(
            dispatch_at(
                &mut shortcuts,
                denied_key,
                KeyState::Pressed,
                Some(no_modifiers),
                Some(key::KEY_F2),
                None,
                false,
                true,
                now,
            ),
            FilterResult::Forward
        ));

        let FilterResult::Intercept(Some(dispatched)) = dispatch_at(
            &mut shortcuts,
            allowed_key,
            KeyState::Pressed,
            Some(no_modifiers),
            Some(key::KEY_F1),
            None,
            false,
            false,
            now,
        ) else {
            panic!("the binding should still match while unlocked");
        };
        assert_eq!(dispatched.lock_authority, LockAuthority::Deny);
    }

    #[test]
    fn a_locked_press_balances_its_release_after_unlocking() {
        let config = sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"sweets.bind("F1", "spawn", { "allowed" }, { allow_when_locked = true })"#,
        )
        .expect("test locked configuration should load");
        let mut shortcuts = ShortcutState::new(&config);
        let keycode = Keycode::new(67);
        let now = Instant::now();
        let no_modifiers = BindingModifiers::new(false, false, false, false);

        assert!(matches!(
            dispatch_at(
                &mut shortcuts,
                keycode,
                KeyState::Pressed,
                Some(no_modifiers),
                Some(key::KEY_F1),
                None,
                false,
                true,
                now,
            ),
            FilterResult::Intercept(Some(_))
        ));
        assert!(matches!(
            dispatch_at(
                &mut shortcuts,
                keycode,
                KeyState::Released,
                Some(no_modifiers),
                Some(key::KEY_F1),
                None,
                false,
                false,
                now,
            ),
            FilterResult::Intercept(None)
        ));
    }

    #[test]
    fn inhibition_forwards_bindings_but_preserves_escape_and_balanced_releases() {
        let mut shortcuts = ShortcutState::new(&sweets_config::Config::default());
        let modifiers = Some(BindingModifiers::new(false, false, false, true));
        let close_key = Keycode::new(24);
        let now = Instant::now();
        let close = filter_at(
            &mut shortcuts,
            close_key,
            KeyState::Pressed,
            modifiers,
            Some(key::KEY_q),
            None,
            true,
            now,
        );
        assert!(matches!(close, FilterResult::Forward));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                close_key,
                KeyState::Released,
                None,
                None,
                None,
                true,
                now,
            ),
            FilterResult::Forward
        ));

        let escape_key = Keycode::new(9);
        let escape = filter_at(
            &mut shortcuts,
            escape_key,
            KeyState::Pressed,
            modifiers,
            Some(key::KEY_Escape),
            None,
            true,
            now,
        );
        assert!(matches!(
            escape,
            FilterResult::Intercept(Some(Action::ToggleShortcutsInhibit))
        ));
        let release = filter_at(
            &mut shortcuts,
            escape_key,
            KeyState::Released,
            None,
            None,
            None,
            true,
            now,
        );
        assert!(matches!(release, FilterResult::Intercept(None)));
    }

    #[test]
    fn chord_matches_after_releasing_its_prefix_modifiers() {
        let mut shortcuts = ShortcutState::new(&chord_config());
        let now = Instant::now();
        let super_only = Some(BindingModifiers::new(false, false, false, true));
        let no_modifiers = Some(BindingModifiers::new(false, false, false, false));
        let prefix_key = Keycode::new(48);
        let final_key = Keycode::new(41);

        assert!(matches!(
            filter_at(
                &mut shortcuts,
                prefix_key,
                KeyState::Pressed,
                super_only,
                Some(key::KEY_b),
                None,
                false,
                now,
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                prefix_key,
                KeyState::Released,
                None,
                None,
                None,
                false,
                now,
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                final_key,
                KeyState::Pressed,
                no_modifiers,
                Some(key::KEY_f),
                None,
                false,
                now + KEY_SEQUENCE_TIMEOUT / 2,
            ),
            FilterResult::Intercept(Some(Action::Spawn(command)))
                if command.program() == "firefox"
        ));
    }

    #[test]
    fn chord_mismatch_consumes_a_balanced_key_pair_and_cancels() {
        let mut shortcuts = ShortcutState::new(&chord_config());
        let now = Instant::now();
        let super_only = Some(BindingModifiers::new(false, false, false, true));
        let no_modifiers = Some(BindingModifiers::new(false, false, false, false));
        let prefix_key = Keycode::new(48);
        let mismatch_key = Keycode::new(40);

        let _ = filter_at(
            &mut shortcuts,
            prefix_key,
            KeyState::Pressed,
            super_only,
            Some(key::KEY_b),
            None,
            false,
            now,
        );
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                mismatch_key,
                KeyState::Pressed,
                no_modifiers,
                Some(key::KEY_d),
                None,
                false,
                now,
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                mismatch_key,
                KeyState::Released,
                None,
                None,
                None,
                false,
                now,
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(41),
                KeyState::Pressed,
                no_modifiers,
                Some(key::KEY_f),
                None,
                false,
                now,
            ),
            FilterResult::Forward
        ));
    }

    #[test]
    fn chord_timeout_forwards_the_next_unbound_key() {
        let mut shortcuts = ShortcutState::new(&chord_config());
        let now = Instant::now();
        let _ = filter_at(
            &mut shortcuts,
            Keycode::new(48),
            KeyState::Pressed,
            Some(BindingModifiers::new(false, false, false, true)),
            Some(key::KEY_b),
            None,
            false,
            now,
        );
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(41),
                KeyState::Pressed,
                Some(BindingModifiers::new(false, false, false, false)),
                Some(key::KEY_f),
                None,
                false,
                now + KEY_SEQUENCE_TIMEOUT,
            ),
            FilterResult::Forward
        ));
    }

    #[test]
    fn binding_replacement_cancels_prefix_but_balances_its_release() {
        let mut shortcuts = ShortcutState::new(&chord_config());
        let now = Instant::now();
        let prefix_key = Keycode::new(48);
        let _ = filter_at(
            &mut shortcuts,
            prefix_key,
            KeyState::Pressed,
            Some(BindingModifiers::new(false, false, false, true)),
            Some(key::KEY_b),
            None,
            false,
            now,
        );
        assert!(shortcuts.pending.is_some());

        shortcuts.replace_bindings(&sweets_config::Config::default());
        assert!(shortcuts.pending.is_none());
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                prefix_key,
                KeyState::Released,
                None,
                None,
                None,
                false,
                now,
            ),
            FilterResult::Intercept(None)
        ));
    }

    #[test]
    fn inhibition_allows_only_sequences_reaching_the_escape_action() {
        let mut shortcuts = ShortcutState::new(&chord_config());
        let now = Instant::now();
        let super_only = Some(BindingModifiers::new(false, false, false, true));
        let no_modifiers = Some(BindingModifiers::new(false, false, false, false));

        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(48),
                KeyState::Pressed,
                super_only,
                Some(key::KEY_b),
                None,
                true,
                now,
            ),
            FilterResult::Forward
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(53),
                KeyState::Pressed,
                super_only,
                Some(key::KEY_x),
                None,
                true,
                now,
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(9),
                KeyState::Pressed,
                no_modifiers,
                Some(key::KEY_Escape),
                None,
                true,
                now,
            ),
            FilterResult::Intercept(Some(Action::ToggleShortcutsInhibit))
        ));
    }

    #[test]
    fn vt_switching_cancels_a_pending_chord() {
        let mut shortcuts = ShortcutState::new(&chord_config());
        let now = Instant::now();
        let _ = filter_at(
            &mut shortcuts,
            Keycode::new(48),
            KeyState::Pressed,
            Some(BindingModifiers::new(false, false, false, true)),
            Some(key::KEY_b),
            None,
            false,
            now,
        );
        let vt =
            VirtualTerminal::from_keysym(key::KEY_XF86Switch_VT_2).expect("bounded test keysym");
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(68),
                KeyState::Pressed,
                None,
                None,
                Some(vt),
                false,
                now,
            ),
            FilterResult::Intercept(Some(Action::ChangeVt(_)))
        ));
        assert!(shortcuts.pending.is_none());
    }
}
