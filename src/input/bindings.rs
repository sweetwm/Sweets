use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use smithay::{
    backend::input::{KeyState, Keycode},
    input::keyboard::{FilterResult, KeysymHandle, ModifiersState, keysyms},
};
use sweets_config::{
    BindingAction, BindingButton, BindingKey, BindingModeIndex, BindingModifiers, BindingScroll,
    BindingTrigger, ColumnEdge as ConfigColumnEdge, ColumnSide as ConfigColumnSide,
    CycleDirection as ConfigCycleDirection, Direction as ConfigDirection,
    LayoutResetScope as ConfigLayoutResetScope, ResizeAxis as ConfigResizeAxis,
    ResizeDirection as ConfigResizeDirection, ScrollDirection,
};
use tracing::error;

use crate::desktop::{
    ColumnEdge, ColumnSide, CycleDirection, Direction, LayoutResetScope, ResizeAxis,
    ResizeDirection, WorkspaceId,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Action {
    ChangeVt(VirtualTerminal),
    Spawn(sweets_config::DirectCommand),
    Close,
    FocusCycle(CycleDirection),
    FocusLast,
    RecentWindows(CycleDirection),
    FocusUrgent,
    SwapWithMaster,
    RotateStack(CycleDirection),
    FocusMaster,
    CenterWindow,
    ConsumeOrExpel(ColumnSide),
    MoveColumn(ColumnSide),
    FocusColumn(ColumnEdge),
    CycleColumnWidth(CycleDirection),
    ToggleFullWidth,
    ExpandColumn,
    MoveFloating(Direction),
    ResizeFloating(ResizeAxis, ResizeDirection),
    CycleLayout(CycleDirection),
    ResetLayout(LayoutResetScope),
    CycleMasterPosition(CycleDirection),
    SetLayout(sweets_config::LayoutKind),
    FocusDirection(Direction),
    FocusOutput(Direction),
    FocusOutputCycle(CycleDirection),
    MoveDirection(Direction),
    MoveToOutput(Direction),
    MoveToOutputCycle(CycleDirection),
    MoveToWorkspace(WorkspaceId),
    Quit,
    ReloadConfig,
    DismissError,
    SetBindingMode(BindingModeIndex),
    ResizeFocused(ResizeAxis, ResizeDirection),
    SwitchWorkspace(WorkspaceId),
    ToggleFloating,
    TogglePin,
    ToggleSpecialWorkspace(sweets_config::SpecialName),
    MoveToSpecialWorkspace(sweets_config::SpecialName),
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
            Self::RecentWindows(CycleDirection::Next) => "recent-next",
            Self::RecentWindows(CycleDirection::Previous) => "recent-previous",
            Self::FocusUrgent => "focus-urgent",
            Self::SwapWithMaster => "swap-with-master",
            Self::RotateStack(_) => "rotate-stack",
            Self::FocusMaster => "focus-master",
            Self::CenterWindow => "center-window",
            Self::ConsumeOrExpel(_) => "consume-or-expel",
            Self::MoveColumn(_) => "move-column",
            Self::FocusColumn(_) => "focus-column",
            Self::CycleColumnWidth(_) => "cycle-column-width",
            Self::ToggleFullWidth => "toggle-full-width",
            Self::ExpandColumn => "expand-column",
            Self::MoveFloating(_) => "move-floating",
            Self::ResizeFloating(_, _) => "resize-floating",
            Self::CycleLayout(_) => "cycle-layout",
            Self::ResetLayout(_) => "reset-layout",
            Self::CycleMasterPosition(_) => "cycle-master-position",
            Self::SetLayout(_) => "set-layout",
            Self::FocusDirection(_) => "focus-direction",
            Self::FocusOutput(_) => "focus-output",
            Self::FocusOutputCycle(_) => "focus-output-cycle",
            Self::MoveDirection(_) => "move-direction",
            Self::MoveToOutput(_) => "move-to-output",
            Self::MoveToOutputCycle(_) => "move-to-output-cycle",
            Self::MoveToWorkspace(_) => "move-to-workspace",
            Self::Quit => "quit",
            Self::ReloadConfig => "reload-config",
            Self::DismissError => "dismiss-error",
            Self::SetBindingMode(_) => "binding-mode",
            Self::ResizeFocused(_, _) => "resize-focused",
            Self::SwitchWorkspace(_) => "switch-workspace",
            Self::ToggleFloating => "toggle-floating",
            Self::TogglePin => "toggle-pin",
            Self::ToggleSpecialWorkspace(_) => "special-toggle",
            Self::SwitchToPreviousWorkspace => "workspace-previous",
            Self::MoveToSpecialWorkspace(_) => "special-move",
            Self::ToggleFullscreen => "toggle-fullscreen",
            Self::ToggleMaximize => "toggle-maximize",
            Self::Minimize => "minimize",
            Self::RestoreMinimized => "restore-minimized",
            Self::ToggleShortcutsInhibit => "toggle-shortcuts-inhibit",
        }
    }
}

/// whether a dispatched action may run while the session is locked
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LockAuthority {
    Deny,
    Allow,
}

/// one matched action together with the authority it was matched under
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

/// interactive grab a mouse binding starts in the pointer path that matched it
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GrabRequest {
    Move,
    Resize,
}

/// what one binding runs when it matches
#[derive(Clone, Debug, Eq, PartialEq)]
enum BoundAction {
    Queued(Action),
    Grab(GrabRequest),
}

/// what a mouse-button binding resolved to
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ButtonMatch {
    Grab(GrabRequest),
    Action(DispatchedAction),
}

/// one complete binding set: the default set, or one declared mode
#[derive(Default)]
struct ModeTrie {
    name: Option<Arc<str>>,
    nodes: Vec<ShortcutNode>,
    scroll_modifiers: Vec<ScrollModifiers>,
}

pub(super) struct ShortcutState {
    modes: Vec<ModeTrie>,
    current: usize,
    pending: Option<PendingSequence>,
    suppressed_keys: HashSet<Keycode>,
    suppressed_buttons: HashSet<u32>,
}

/// one modifier set that owns scroll bindings, and whether any of them may run
/// while the session is locked
#[derive(Clone, Copy)]
struct ScrollModifiers {
    modifiers: BindingModifiers,
    allows_when_locked: bool,
}

#[derive(Default)]
struct ShortcutNode {
    children: HashMap<BindingTrigger, usize>,
    action: Option<BoundAction>,
    allows_inhibited: bool,
    allows_when_locked: bool,
    /// rate limit and last run of a scroll binding; zero for every other kind
    cooldown: Duration,
    last_run: Option<Instant>,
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

/// position of the default binding set, which is always present
const DEFAULT_MODE: usize = 0;

/// canonical modifier set a binding is matched against
/// the modifier set held right now, with a level shift reading as none held
pub(crate) fn binding_modifiers_for(modifiers: &ModifiersState) -> BindingModifiers {
    binding_modifiers(modifiers).unwrap_or(BindingModifiers::new(false, false, false, false))
}

pub(super) fn binding_modifiers(modifiers: &ModifiersState) -> Option<BindingModifiers> {
    (!modifiers.iso_level3_shift && !modifiers.iso_level5_shift).then(|| {
        BindingModifiers::new(
            modifiers.ctrl,
            modifiers.shift,
            modifiers.alt,
            modifiers.logo,
        )
    })
}

impl ShortcutState {
    pub(super) fn new(config: &sweets_config::Config) -> Self {
        let mut state = Self {
            modes: Vec::new(),
            current: DEFAULT_MODE,
            pending: None,
            suppressed_keys: HashSet::new(),
            suppressed_buttons: HashSet::new(),
        };
        state.replace_bindings(config);
        state
    }

    /// rebuilds every set and returns to the default one. A reload is one of
    /// the three ways out of a mode whose own exit binding is wrong
    pub(super) fn replace_bindings(&mut self, config: &sweets_config::Config) {
        self.pending = None;
        self.current = DEFAULT_MODE;
        self.modes.clear();
        self.modes.push(build_trie(None, config.bindings()));
        for mode in config.binding_modes() {
            self.modes.push(build_trie(
                Some(Arc::from(mode.name().as_str())),
                mode.bindings(),
            ));
        }
    }

    /// name of the active set, absent while the default set is active
    pub(super) fn mode_name(&self) -> Option<&str> {
        self.modes
            .get(self.current)
            .and_then(|mode| mode.name.as_deref())
    }

    /// selects one binding set, cancelling any sequence pending in the set it
    /// leaves. Returns whether the active set actually changed
    pub(super) fn set_mode(&mut self, index: BindingModeIndex) -> bool {
        let selected = match index.named_position() {
            None => DEFAULT_MODE,
            Some(position) => match position.checked_add(1) {
                Some(selected) if selected < self.modes.len() => selected,
                // a reload can retire a mode a queued action still names.
                _ => {
                    error!("discarding a binding-mode action naming a retired mode");
                    return false;
                }
            },
        };
        if selected == self.current {
            return false;
        }
        self.current = selected;
        self.pending = None;
        true
    }

    /// returns to the default set, whatever asked for it
    pub(super) fn reset_mode(&mut self) -> bool {
        self.set_mode(BindingModeIndex::DEFAULT)
    }

    fn resolving_mode(&self, locked: bool) -> usize {
        if locked { DEFAULT_MODE } else { self.current }
    }
}

/// builds one set's trie, reporting any binding the configuration boundary
/// should already have refused
fn build_trie(name: Option<Arc<str>>, bindings: &[sweets_config::Binding]) -> ModeTrie {
    let mut trie = ModeTrie {
        name,
        nodes: vec![ShortcutNode::default()],
        scroll_modifiers: Vec::new(),
    };
    for binding in bindings {
        let Some(action) = bound_action(binding.action()) else {
            error!("discarding an internally invalid configured action");
            continue;
        };
        let allows_inhibited =
            matches!(action, BoundAction::Queued(Action::ToggleShortcutsInhibit));
        let allows_when_locked = binding.allows_when_locked();
        let mut node = 0;
        let mut path = vec![0];
        for trigger in binding.sequence() {
            let child = if let Some(child) = trie.nodes[node].children.get(trigger) {
                *child
            } else {
                let child = trie.nodes.len();
                trie.nodes.push(ShortcutNode::default());
                trie.nodes[node].children.insert(*trigger, child);
                child
            };
            node = child;
            path.push(node);
        }
        if trie.nodes[node].action.replace(action).is_some() {
            error!("discarding a duplicate canonical configured binding");
        }
        if allows_inhibited {
            for node in path {
                trie.nodes[node].allows_inhibited = true;
            }
        }
        // only the leaf is marked
        trie.nodes[node].allows_when_locked = allows_when_locked;
        trie.nodes[node].cooldown = binding.cooldown().interval();
        if let [BindingTrigger::Scroll(scroll)] = binding.sequence() {
            trie.record_scroll_modifiers(scroll.modifiers(), allows_when_locked);
        }
    }
    trie
}

impl ModeTrie {
    /// records that one modifier set owns a scroll binding, so an axis frame
    /// held under it is consumed whichever direction it turns
    fn record_scroll_modifiers(&mut self, modifiers: BindingModifiers, allows_when_locked: bool) {
        if let Some(existing) = self
            .scroll_modifiers
            .iter_mut()
            .find(|existing| existing.modifiers == modifiers)
        {
            existing.allows_when_locked |= allows_when_locked;
            return;
        }
        self.scroll_modifiers.push(ScrollModifiers {
            modifiers,
            allows_when_locked,
        });
    }
}

impl ShortcutState {
    pub(super) fn scroll_is_bound(
        &self,
        modifiers: Option<BindingModifiers>,
        locked: bool,
    ) -> bool {
        let Some(modifiers) = modifiers else {
            return false;
        };
        let Some(trie) = self.modes.get(self.resolving_mode(locked)) else {
            return false;
        };
        trie.scroll_modifiers.iter().any(|candidate| {
            candidate.modifiers == modifiers && (!locked || candidate.allows_when_locked)
        })
    }

    pub(super) fn match_scroll(
        &mut self,
        direction: ScrollDirection,
        modifiers: Option<BindingModifiers>,
        locked: bool,
        now: Instant,
    ) -> Option<DispatchedAction> {
        let modifiers = modifiers?;
        let mode = self.resolving_mode(locked);
        let trigger = BindingTrigger::Scroll(BindingScroll::new(modifiers, direction));
        let trie = self.modes.get_mut(mode)?;
        let node = *trie.nodes.first()?.children.get(&trigger)?;
        let node = trie.nodes.get_mut(node)?;
        if locked && !node.allows_when_locked {
            return None;
        }
        if node
            .last_run
            .is_some_and(|last| now.duration_since(last) < node.cooldown)
        {
            return None;
        }
        let BoundAction::Queued(action) = node.action.clone()? else {
            // a grab holds the button that started it, and the configuration
            // boundary refuses one on any other trigger
            error!("discarding an internally invalid configured scroll binding");
            return None;
        };
        node.last_run = Some(now);
        Some(self.dispatched(action, locked))
    }

    /// resolves one pointer-button press, and records the button so its release
    /// is swallowed rather than reaching the client as an unmatched press
    pub(super) fn match_button(
        &mut self,
        button: u32,
        modifiers: Option<BindingModifiers>,
        locked: bool,
    ) -> Option<ButtonMatch> {
        let modifiers = modifiers?;
        let mode = self.resolving_mode(locked);
        let trigger = BindingTrigger::Button(BindingButton::new(modifiers, button));
        let trie = self.modes.get(mode)?;
        let node = trie
            .nodes
            .get(*trie.nodes.first()?.children.get(&trigger)?)?;
        if locked && !node.allows_when_locked {
            return None;
        }
        match node.action.clone()? {
            BoundAction::Grab(request) => Some(ButtonMatch::Grab(request)),
            BoundAction::Queued(action) => {
                self.suppressed_buttons.insert(button);
                Some(ButtonMatch::Action(self.dispatched(action, locked)))
            }
        }
    }

    /// whether this release completes a press Sweets already consumed
    pub(super) fn release_suppressed_button(&mut self, button: u32) -> bool {
        self.suppressed_buttons.remove(&button)
    }

    fn dispatched(&self, action: Action, locked: bool) -> DispatchedAction {
        if locked {
            DispatchedAction::allowed(action)
        } else {
            DispatchedAction::denied(action)
        }
    }

    pub(super) fn clear_suppressed_input(&mut self) {
        self.pending = None;
        self.suppressed_keys.clear();
        self.suppressed_buttons.clear();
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
        let active_modifiers = binding_modifiers(modifiers);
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

    /// resolves one key press against the bindings the lock screen permits
    pub(super) fn filter_locked(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: &ModifiersState,
        keysym: KeysymHandle<'_>,
    ) -> FilterResult<Option<DispatchedAction>> {
        self.pending = None;
        let active_modifiers = binding_modifiers(modifiers);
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

        let mode = self.resolving_mode(event.locked);
        // a mode change and a lock both clear the pending sequence, so a
        // retained node always indexes the set now resolving
        let Some(nodes) = self.modes.get(mode).map(|trie| trie.nodes.as_slice()) else {
            return FilterResult::Forward;
        };
        if self.pending.is_some_and(|pending| now >= pending.deadline) {
            self.pending = None;
        }
        if inhibited
            && self.pending.is_some_and(|pending| {
                !nodes
                    .get(pending.node)
                    .is_some_and(|node| node.allows_inhibited)
            })
        {
            self.pending = None;
        }

        let starting_node = self.pending.map_or(0, |pending| pending.node);
        let Some(key) = event
            .modifiers
            .zip(event.keysym)
            .map(|(modifiers, keysym)| BindingTrigger::Key(BindingKey::new(modifiers, keysym)))
        else {
            return self.consume_mismatch(event.keycode, starting_node);
        };
        let Some(child) = nodes
            .get(starting_node)
            .and_then(|node| node.children.get(&key).copied())
        else {
            return self.consume_mismatch(event.keycode, starting_node);
        };
        let Some(child_node) = nodes.get(child) else {
            return self.consume_mismatch(event.keycode, starting_node);
        };
        if inhibited && !child_node.allows_inhibited {
            return self.consume_mismatch(event.keycode, starting_node);
        }
        if event.locked && !child_node.allows_when_locked {
            return self.consume_mismatch(event.keycode, starting_node);
        }

        if let Some(action) = child_node.action.clone() {
            self.pending = None;
            self.suppressed_keys.insert(event.keycode);
            let BoundAction::Queued(action) = action else {
                // a grab holds the button that started it, and the
                // configuration boundary refuses one on a key binding
                error!("discarding an internally invalid configured key binding");
                return FilterResult::Intercept(None);
            };
            return FilterResult::Intercept(Some(self.dispatched(action, event.locked)));
        }
        if child_node.children.is_empty() {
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

const fn runtime_side(side: ConfigColumnSide) -> ColumnSide {
    match side {
        ConfigColumnSide::Left => ColumnSide::Left,
        ConfigColumnSide::Right => ColumnSide::Right,
    }
}

fn bound_action(action: &BindingAction) -> Option<BoundAction> {
    if let BindingAction::MoveWindow = action {
        return Some(BoundAction::Grab(GrabRequest::Move));
    }
    if let BindingAction::ResizeWindow = action {
        return Some(BoundAction::Grab(GrabRequest::Resize));
    }
    let action = match action {
        BindingAction::Spawn(command) => Action::Spawn(command.clone()),
        BindingAction::Close => Action::Close,
        BindingAction::Quit => Action::Quit,
        BindingAction::ReloadConfig => Action::ReloadConfig,
        BindingAction::DismissError => Action::DismissError,
        BindingAction::SetMode(index) => Action::SetBindingMode(*index),
        BindingAction::ToggleShortcutsInhibit => Action::ToggleShortcutsInhibit,
        BindingAction::ToggleFloating => Action::ToggleFloating,
        BindingAction::TogglePin => Action::TogglePin,
        BindingAction::ToggleSpecialWorkspace(name) => Action::ToggleSpecialWorkspace(name.clone()),
        BindingAction::SwitchToPreviousWorkspace => Action::SwitchToPreviousWorkspace,
        BindingAction::MoveToSpecialWorkspace(name) => Action::MoveToSpecialWorkspace(name.clone()),
        BindingAction::ToggleFullscreen => Action::ToggleFullscreen,
        BindingAction::ToggleMaximize => Action::ToggleMaximize,
        BindingAction::Minimize => Action::Minimize,
        BindingAction::RestoreMinimized => Action::RestoreMinimized,
        BindingAction::FocusLast => Action::FocusLast,
        BindingAction::RecentWindows(direction) => Action::RecentWindows(runtime_cycle(*direction)),
        BindingAction::FocusUrgent => Action::FocusUrgent,
        BindingAction::SwapWithMaster => Action::SwapWithMaster,
        BindingAction::RotateStack(direction) => Action::RotateStack(runtime_cycle(*direction)),
        BindingAction::FocusMaster => Action::FocusMaster,
        BindingAction::CenterWindow => Action::CenterWindow,
        BindingAction::ConsumeOrExpel(side) => Action::ConsumeOrExpel(runtime_side(*side)),
        BindingAction::MoveColumn(side) => Action::MoveColumn(runtime_side(*side)),
        BindingAction::FocusColumn(edge) => Action::FocusColumn(match edge {
            ConfigColumnEdge::First => ColumnEdge::First,
            ConfigColumnEdge::Last => ColumnEdge::Last,
        }),
        BindingAction::CycleColumnWidth(direction) => {
            Action::CycleColumnWidth(runtime_cycle(*direction))
        }
        BindingAction::ToggleFullWidth => Action::ToggleFullWidth,
        BindingAction::ExpandColumn => Action::ExpandColumn,
        BindingAction::FocusCycle(direction) => Action::FocusCycle(runtime_cycle(*direction)),
        BindingAction::CycleLayout(direction) => Action::CycleLayout(runtime_cycle(*direction)),
        BindingAction::ResetLayout(scope) => Action::ResetLayout(match scope {
            ConfigLayoutResetScope::Current => LayoutResetScope::Current,
            ConfigLayoutResetScope::All => LayoutResetScope::All,
        }),
        BindingAction::CycleMasterPosition(direction) => {
            Action::CycleMasterPosition(runtime_cycle(*direction))
        }
        BindingAction::SetLayout(layout) => Action::SetLayout(*layout),
        BindingAction::FocusDirection(direction) => {
            Action::FocusDirection(runtime_direction(*direction))
        }
        BindingAction::FocusOutput(direction) => Action::FocusOutput(runtime_direction(*direction)),
        BindingAction::FocusOutputCycle(direction) => {
            Action::FocusOutputCycle(runtime_cycle(*direction))
        }
        BindingAction::MoveDirection(direction) => {
            Action::MoveDirection(runtime_direction(*direction))
        }
        BindingAction::MoveToOutput(direction) => {
            Action::MoveToOutput(runtime_direction(*direction))
        }
        BindingAction::MoveToOutputCycle(direction) => {
            Action::MoveToOutputCycle(runtime_cycle(*direction))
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
        // both are answered above, before any queued action is built
        BindingAction::MoveWindow | BindingAction::ResizeWindow => return None,
    };
    Some(BoundAction::Queued(action))
}

fn runtime_cycle(direction: ConfigCycleDirection) -> CycleDirection {
    match direction {
        ConfigCycleDirection::Next => CycleDirection::Next,
        ConfigCycleDirection::Previous => CycleDirection::Previous,
    }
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
    use std::{
        path::Path,
        time::{Duration, Instant},
    };

    use smithay::{
        backend::input::{KeyState, Keycode},
        input::keyboard::{FilterResult, keysyms as key},
    };
    use sweets_config::BindingModifiers;

    use super::{
        Action, ButtonMatch, DispatchedAction, GrabRequest, KEY_SEQUENCE_TIMEOUT, LockAuthority,
        ScrollDirection, ShortcutEvent, ShortcutState, VirtualTerminal,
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

    #[expect(
        clippy::too_many_arguments,
        reason = "a shortcut event carries every field the filter reads"
    )]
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

    #[expect(
        clippy::too_many_arguments,
        reason = "a shortcut event carries every field the filter reads, plus the lock state"
    )]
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

        // an emergency binding is not opted in, so the lock client still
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

        // an unbound key is forwarded for the same reason: a password must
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

    fn pointer_config() -> sweets_config::Config {
        sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"
                sweets.bind_mouse("MOD+BTN_MIDDLE", "close")
                sweets.bind_mouse("MOD+BTN_SIDE", "spawn", { "foot" }, { allow_when_locked = true })
                sweets.bind_scroll("MOD+ScrollDown", "focus_next", { cooldown = 200 })
                sweets.bind_scroll("MOD+ScrollUp", "focus_prev")
            "#,
        )
        .expect("test pointer configuration should load")
    }

    const SUPER: Option<BindingModifiers> = Some(BindingModifiers::new(false, false, false, true));

    #[test]
    fn a_mouse_binding_shares_the_trie_with_the_built_in_grabs() {
        let mut shortcuts = ShortcutState::new(&pointer_config());
        assert_eq!(
            shortcuts.match_button(0x110, SUPER, false),
            Some(ButtonMatch::Grab(GrabRequest::Move)),
            "the built-in move grab survives an unrelated mouse declaration"
        );
        assert_eq!(
            shortcuts.match_button(0x111, SUPER, false),
            Some(ButtonMatch::Grab(GrabRequest::Resize))
        );
        assert_eq!(
            shortcuts.match_button(0x112, SUPER, false),
            Some(ButtonMatch::Action(DispatchedAction::denied(Action::Close)))
        );
        assert!(
            shortcuts.release_suppressed_button(0x112),
            "a queued action swallows its own release"
        );
        assert!(!shortcuts.release_suppressed_button(0x112));
        assert!(
            !shortcuts.release_suppressed_button(0x110),
            "a grab consumes its own release rather than the suppression table"
        );
        assert_eq!(shortcuts.match_button(0x112, None, false), None);
        assert_eq!(
            shortcuts.match_button(
                0x112,
                Some(BindingModifiers::new(true, false, false, false)),
                false
            ),
            None
        );
    }

    /// the locked filter treats a mouse binding exactly as it treats a key one
    #[test]
    fn only_an_authorized_mouse_binding_runs_while_locked() {
        let mut shortcuts = ShortcutState::new(&pointer_config());
        assert_eq!(shortcuts.match_button(0x112, SUPER, true), None);
        assert_eq!(
            shortcuts.match_button(0x110, SUPER, true),
            None,
            "a grab is never authorized because only a spawn may be"
        );
        let Some(ButtonMatch::Action(dispatched)) = shortcuts.match_button(0x113, SUPER, true)
        else {
            panic!("an authorized mouse spawn should match while locked");
        };
        assert_eq!(dispatched.lock_authority, LockAuthority::Allow);
        assert!(matches!(dispatched.action, Action::Spawn(_)));
    }

    #[test]
    fn a_scroll_cooldown_rate_limits_without_a_timer() {
        let mut shortcuts = ShortcutState::new(&pointer_config());
        let start = Instant::now();
        let fire = |shortcuts: &mut ShortcutState, at| {
            shortcuts.match_scroll(ScrollDirection::Down, SUPER, false, at)
        };
        assert!(fire(&mut shortcuts, start).is_some());
        assert!(
            fire(&mut shortcuts, start + Duration::from_millis(199)).is_none(),
            "a second detent inside the cooldown is dropped"
        );
        assert!(fire(&mut shortcuts, start + Duration::from_millis(200)).is_some());
        assert!(
            shortcuts
                .match_scroll(ScrollDirection::Up, SUPER, false, start)
                .is_some(),
            "the cooldown belongs to one binding rather than to scrolling"
        );
        assert!(
            shortcuts
                .match_scroll(ScrollDirection::Left, SUPER, false, start)
                .is_none()
        );
    }

    /// a bound modifier owns every direction, so one gesture cannot both run a
    /// binding and scroll the focused client
    #[test]
    fn a_bound_modifier_consumes_every_scroll_direction() {
        let shortcuts = ShortcutState::new(&pointer_config());
        assert!(shortcuts.scroll_is_bound(SUPER, false));
        assert!(
            !shortcuts.scroll_is_bound(SUPER, true),
            "no scroll binding here is authorized while locked"
        );
        assert!(!shortcuts.scroll_is_bound(None, false));
        assert!(
            !shortcuts
                .scroll_is_bound(Some(BindingModifiers::new(false, true, false, true)), false)
        );

        let unbound = ShortcutState::new(&chord_config());
        assert!(
            !unbound.scroll_is_bound(SUPER, false),
            "a session that binds no scroll never consumes one"
        );
    }

    /// a pointer trigger is a complete binding, so it neither advances nor
    /// cancels a key sequence that is still waiting for its next step
    #[test]
    fn pointer_input_leaves_a_pending_key_sequence_alone() {
        let mut shortcuts = ShortcutState::new(&pointer_config());
        let mixed = sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"
                sweets.bind("MOD+b f", "spawn", { "firefox" })
                sweets.bind_mouse("MOD+BTN_MIDDLE", "close")
            "#,
        )
        .expect("test mixed configuration should load");
        shortcuts.replace_bindings(&mixed);
        let now = Instant::now();
        let _ = filter_at(
            &mut shortcuts,
            Keycode::new(48),
            KeyState::Pressed,
            SUPER,
            Some(key::KEY_b),
            None,
            false,
            now,
        );
        assert!(shortcuts.pending.is_some());
        assert_eq!(
            shortcuts.match_button(0x112, SUPER, false),
            Some(ButtonMatch::Action(DispatchedAction::denied(Action::Close)))
        );
        assert!(shortcuts.pending.is_some());
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(41),
                KeyState::Pressed,
                Some(BindingModifiers::new(false, false, false, false)),
                Some(key::KEY_f),
                None,
                false,
                now,
            ),
            FilterResult::Intercept(Some(Action::Spawn(_)))
        ));
    }
}

#[cfg(test)]
mod mode_tests {
    use std::{path::Path, time::Instant};

    use smithay::{
        backend::input::{KeyState, Keycode},
        input::keyboard::{FilterResult, keysyms as key},
    };
    use sweets_config::{BindingModeIndex, BindingModifiers};

    use super::{
        Action, ResizeAxis, ResizeDirection, ShortcutEvent, ShortcutState, VirtualTerminal,
    };

    const LEFT: Keycode = Keycode::new(113);
    const ESCAPE: Keycode = Keycode::new(9);
    const R: Keycode = Keycode::new(27);

    fn mode_config() -> sweets_config::Config {
        sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"
                sweets.bind("MOD+r", "mode", "resize")
                sweets.mode("resize", function()
                    sweets.bind("Left", "resize_shrink")
                    sweets.bind("Escape", "mode", "default")
                    sweets.bind("MOD+b f", "spawn", { "firefox" })
                end)
            "#,
        )
        .expect("test mode configuration should load")
    }

    fn none() -> Option<BindingModifiers> {
        Some(BindingModifiers::new(false, false, false, false))
    }

    fn logo() -> Option<BindingModifiers> {
        Some(BindingModifiers::new(false, false, false, true))
    }

    fn press(
        shortcuts: &mut ShortcutState,
        keycode: Keycode,
        modifiers: Option<BindingModifiers>,
        keysym: u32,
    ) -> FilterResult<Option<Action>> {
        key_event(
            shortcuts,
            keycode,
            KeyState::Pressed,
            modifiers,
            keysym,
            false,
        )
    }

    fn key_event(
        shortcuts: &mut ShortcutState,
        keycode: Keycode,
        state: KeyState,
        modifiers: Option<BindingModifiers>,
        keysym: u32,
        locked: bool,
    ) -> FilterResult<Option<Action>> {
        let result = shortcuts.filter_key(
            ShortcutEvent {
                keycode,
                state,
                modifiers,
                keysym: Some(keysym),
                virtual_terminal: None,
                locked,
            },
            false,
            Instant::now(),
        );
        match result {
            FilterResult::Forward => FilterResult::Forward,
            FilterResult::Intercept(dispatched) => {
                FilterResult::Intercept(dispatched.map(|dispatched| dispatched.action))
            }
        }
    }

    fn resize_mode() -> BindingModeIndex {
        // the one declared mode always occupies the first named position
        let mut shortcuts = ShortcutState::new(&mode_config());
        assert!(shortcuts.mode_name().is_none());
        let FilterResult::Intercept(Some(Action::SetBindingMode(index))) =
            press(&mut shortcuts, R, logo(), key::KEY_r)
        else {
            panic!("MOD+r should enter the mode");
        };
        index
    }

    #[test]
    fn a_mode_replaces_the_default_set_and_is_left_by_its_own_binding() {
        let mut shortcuts = ShortcutState::new(&mode_config());

        // the mode's bare keys mean nothing until it is entered
        assert!(matches!(
            press(&mut shortcuts, LEFT, none(), key::KEY_Left),
            FilterResult::Forward
        ));

        assert!(shortcuts.set_mode(resize_mode()));
        assert_eq!(shortcuts.mode_name(), Some("resize"));
        assert!(matches!(
            press(&mut shortcuts, LEFT, none(), key::KEY_Left),
            FilterResult::Intercept(Some(Action::ResizeFocused(
                ResizeAxis::Horizontal,
                ResizeDirection::Shrink,
            )))
        ));

        let FilterResult::Intercept(Some(Action::SetBindingMode(index))) =
            press(&mut shortcuts, ESCAPE, none(), key::KEY_Escape)
        else {
            panic!("Escape should leave the mode");
        };
        assert!(index.is_default());
        assert!(shortcuts.set_mode(index));
        assert!(shortcuts.mode_name().is_none());
        assert!(matches!(
            press(&mut shortcuts, LEFT, none(), key::KEY_Left),
            FilterResult::Forward
        ));
    }

    #[test]
    fn a_key_held_across_a_mode_change_still_balances_its_release() {
        let mut shortcuts = ShortcutState::new(&mode_config());
        assert!(shortcuts.set_mode(resize_mode()));

        // the press is consumed by the mode's own binding
        assert!(matches!(
            press(&mut shortcuts, LEFT, none(), key::KEY_Left),
            FilterResult::Intercept(Some(_))
        ));
        assert!(shortcuts.reset_mode());

        // its release is resolved outside every set, so the client never sees
        // half a key even though the set that consumed the press is gone
        assert!(matches!(
            key_event(
                &mut shortcuts,
                LEFT,
                KeyState::Released,
                none(),
                key::KEY_Left,
                false,
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            key_event(
                &mut shortcuts,
                LEFT,
                KeyState::Released,
                none(),
                key::KEY_Left,
                false,
            ),
            FilterResult::Forward
        ));
    }

    #[test]
    fn a_mode_change_cancels_a_sequence_pending_in_the_set_it_leaves() {
        let mut shortcuts = ShortcutState::new(&mode_config());
        assert!(shortcuts.set_mode(resize_mode()));

        let prefix = Keycode::new(56);
        assert!(matches!(
            press(&mut shortcuts, prefix, logo(), key::KEY_b),
            FilterResult::Intercept(None)
        ));
        assert!(shortcuts.reset_mode());

        // the pending node belonged to the set just left, so the next key is
        // an ordinary unbound press rather than a lookup into another trie
        let f = Keycode::new(41);
        assert!(matches!(
            press(&mut shortcuts, f, none(), key::KEY_f),
            FilterResult::Forward
        ));
    }

    #[test]
    fn emergency_bindings_stay_reachable_from_every_mode() {
        let mut shortcuts = ShortcutState::new(&mode_config());
        assert!(shortcuts.set_mode(resize_mode()));

        // a reload is the escape hatch a mode whose own exit binding is wrong
        // is left by, and it must be reachable from inside the mode
        let shift_logo = Some(BindingModifiers::new(false, true, false, true));
        assert!(matches!(
            press(&mut shortcuts, R, shift_logo, key::KEY_r),
            FilterResult::Intercept(Some(Action::ReloadConfig))
        ));
    }

    #[test]
    fn a_locked_session_resolves_against_the_default_set() {
        let mut shortcuts = ShortcutState::new(&mode_config());
        assert!(shortcuts.set_mode(resize_mode()));

        // the lock boundary does not depend on the lock-entry path having
        // reset the mode first: locked input never sees a mode's bindings
        assert!(matches!(
            key_event(
                &mut shortcuts,
                LEFT,
                KeyState::Pressed,
                none(),
                key::KEY_Left,
                true,
            ),
            FilterResult::Forward
        ));
        assert_eq!(shortcuts.mode_name(), Some("resize"));
    }

    #[test]
    fn a_reload_returns_to_the_default_set() {
        let mut shortcuts = ShortcutState::new(&mode_config());
        assert!(shortcuts.set_mode(resize_mode()));
        assert_eq!(shortcuts.mode_name(), Some("resize"));

        shortcuts.replace_bindings(&sweets_config::Config::default());
        assert!(shortcuts.mode_name().is_none());
        assert!(matches!(
            press(&mut shortcuts, LEFT, none(), key::KEY_Left),
            FilterResult::Forward
        ));
    }

    #[test]
    fn an_action_naming_a_retired_mode_is_discarded() {
        let mut shortcuts = ShortcutState::new(&mode_config());
        let retired = resize_mode();
        shortcuts.replace_bindings(&sweets_config::Config::default());

        assert!(!shortcuts.set_mode(retired));
        assert!(shortcuts.mode_name().is_none());
    }

    #[test]
    fn a_vt_switch_keysym_is_unaffected_by_the_active_mode() {
        let mut shortcuts = ShortcutState::new(&mode_config());
        assert!(shortcuts.set_mode(resize_mode()));

        let result = shortcuts.filter_key(
            ShortcutEvent {
                keycode: Keycode::new(66),
                state: KeyState::Pressed,
                modifiers: none(),
                keysym: Some(key::KEY_XF86Switch_VT_3),
                virtual_terminal: VirtualTerminal::from_keysym(key::KEY_XF86Switch_VT_3),
                locked: false,
            },
            false,
            Instant::now(),
        );
        assert!(matches!(
            result,
            FilterResult::Intercept(Some(dispatched))
                if matches!(dispatched.action, Action::ChangeVt(_))
        ));
    }
}
