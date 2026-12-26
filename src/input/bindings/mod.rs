use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use smithay::{
    backend::input::{KeyState, Keycode},
    input::keyboard::{FilterResult, Keysym, KeysymHandle, ModifiersState, keysyms},
};
use sweets_config::{
    BindingAction, BindingButton, BindingContext, BindingLayout, BindingModeIndex,
    BindingModeUnmatched, BindingModifiers, BindingScroll, BindingTrigger,
    ColumnSide as ConfigColumnSide, ColumnTarget, CycleDirection as ConfigCycleDirection,
    Direction as ConfigDirection, LayoutResetScope as ConfigLayoutResetScope,
    RecentWindowsSelection, ResizeAxis as ConfigResizeAxis,
    ResizeDirection as ConfigResizeDirection, ScrollDirection,
};
use tracing::{debug, error, trace};

mod context;
mod hold;
#[cfg(test)]
mod layout_tests;
mod matching;

use matching::{current_keysym, exact_key_child, key_child};

use super::repeat::{
    BindingRepeat, BindingRepeatCancel, BindingRepeatTimerUpdate, HeldBinding, KeyRepeat,
};
use crate::desktop::{
    ColumnMove, ColumnSide, CycleDirection, Direction, LayoutResetScope, ResizeAxis,
    ResizeDirection, WorkspaceId,
};
pub(crate) use hold::HoldTimerUpdate;
use hold::{BindingHoldState, PendingHold};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Action {
    GroupToggle,
    GroupLockToggle,
    TabBar(sweets_config::TabBarAction),
    GroupJoin(Direction),
    GroupLeave,
    Tab(crate::desktop::TabSelection),
    TabMove(CycleDirection),
    Noop,
    ChangeVt(VirtualTerminal),
    Spawn(sweets_config::DirectCommand),
    LaunchTerminal,
    Close,
    ForceClose,
    CloseRecentSelection,
    FocusCycle(CycleDirection),
    FocusLast(Option<RecentWindowsSelection>),
    FocusWindowMode(sweets_config::FocusWindowMode),
    RecentWindows(CycleDirection, RecentWindowsSelection),
    CommitRecentWindows,
    CancelRecentWindows,
    FocusUrgent(sweets_config::FocusUrgentFallback),
    FocusWindow {
        matcher: Arc<sweets_config::RuleMatcher>,
        spawn: Option<sweets_config::DirectCommand>,
    },
    SwapWithMaster,
    RotateStack(CycleDirection),
    MoveCycle(CycleDirection),
    FocusMaster,
    CenterWindow,
    CenterVisibleColumns,
    SetFloatingGeometry(Arc<sweets_config::FloatingGeometryPreset>),
    ConsumeOrExpel(ColumnSide),
    MoveColumn(ColumnMove),
    FocusColumn(ColumnTarget),
    StripStep(ConfigCycleDirection),
    SetColumnWidth(sweets_config::ColumnWidth),
    CycleColumnWidth(CycleDirection),
    CycleMemberSize(CycleDirection),
    ResetMemberSize,
    ToggleFullWidth,
    ExpandColumn,
    MoveFloating(Direction, crate::desktop::FloatingMove),
    GrowFloatingToEdge(Direction),
    ResizeFloating(ResizeAxis, ResizeDirection),
    CycleLayout(CycleDirection),
    ResetLayout(LayoutResetScope),
    ChangeGaps(sweets_config::GapsTarget, ResizeDirection),
    ToggleGaps,
    CycleMasterPosition(CycleDirection),
    ChangeMasterCount(sweets_config::MasterCountChange),
    SetLayout(sweets_config::LayoutKind),
    FocusDirection(Direction),
    FocusOrWorkspace(Direction),
    FocusOutput(Direction),
    FocusOutputTarget(sweets_config::MonitorSelector),
    FocusOutputCycle(CycleDirection),
    SwapWorkspaceOutput(Direction),
    SwapWorkspaceOutputCycle(CycleDirection),
    MoveDirection(Direction),
    MoveOrWorkspace(Direction, Option<bool>),
    MoveToOutput(Direction),
    MoveToOutputTarget(sweets_config::MonitorSelector),
    MoveToOutputCycle(CycleDirection),
    MoveToOutputKeepNumber(Direction),
    MoveToOutputCycleKeepNumber(CycleDirection),
    MoveToWorkspace(WorkspaceId, Option<bool>),
    MoveColumnToWorkspace(WorkspaceId, Option<bool>),
    MoveColumnToOutput(sweets_config::ColumnOutputTarget),
    MoveToRelativeWorkspace(CycleDirection, Option<bool>),
    Quit {
        mode: sweets_config::QuitMode,
        trigger: Option<String>,
    },
    ReloadConfig,
    DismissError,
    ShowBindings,
    HideCursor,
    ShowCursor,
    SetBindingMode(BindingModeIndex),
    ResizeFocused(ResizeAxis, ResizeDirection),
    SwitchWorkspace {
        workspace: WorkspaceId,
        spawn: Option<sweets_config::DirectCommand>,
    },
    SwitchToEmptyWorkspace,
    MoveToEmptyWorkspace(Option<bool>),
    SwitchRelativeWorkspace(CycleDirection),
    ToggleFloating,
    ToggleAllFloating,
    ToggleOpenAsFloating,
    RaiseFloating,
    LowerFloating,
    ToggleStacking(sweets_config::StackingToggle),
    ToggleOpacity,
    ToggleOverview(Option<sweets_config::OverviewStyle>),
    ToggleOverviewHints,
    OverviewHintKey(u32),
    ToggleGamingMode,
    ToggleDebugDamage,
    MonitorPower(
        sweets_config::MonitorPower,
        sweets_config::MonitorPowerTarget,
    ),
    TogglePin,
    Scratchpad {
        name: sweets_config::ScratchpadName,
        action: sweets_config::ScratchpadAction,
    },
    ToggleSpecialWorkspace {
        name: sweets_config::SpecialName,
        spawn: Option<sweets_config::DirectCommand>,
    },
    MoveToSpecialWorkspace(sweets_config::SpecialName),
    SelectSpecialWorkspace {
        name: sweets_config::SpecialName,
        action: sweets_config::SpecialViewAction,
    },
    SwitchToPreviousWorkspace,
    ToggleFullscreen,
    ToggleWindowedFullscreen,
    ToggleMaximize,
    Minimize,
    RestoreMinimized,
    ToggleShortcutsInhibit,
    ToggleInput(sweets_config::InputSelector),
    SetKeyboardLayout(sweets_config::KeyboardLayoutTarget),
}

impl Action {
    pub(crate) fn log_name(&self) -> &'static str {
        match self {
            Self::Noop => "noop",
            Self::ChangeVt(_) => "change-vt",
            Self::Spawn(_) => "spawn",
            Self::LaunchTerminal => "launch_terminal",
            Self::Close => "close",
            Self::ForceClose => "force-close",
            Self::CloseRecentSelection => "close-recent-selection",
            Self::FocusCycle(_) => "focus-cycle",
            Self::FocusLast(_) => "focus-last",
            Self::FocusWindowMode(mode) => mode.action_name(),
            Self::RecentWindows(CycleDirection::Next, _) => "recent-next",
            Self::RecentWindows(CycleDirection::Previous, _) => "recent-previous",
            Self::CommitRecentWindows => "recent-commit",
            Self::CancelRecentWindows => "recent-cancel",
            Self::FocusUrgent(_) => "focus-urgent",
            Self::FocusWindow { .. } => "focus-window",
            Self::SwapWithMaster => "swap-with-master",
            Self::RotateStack(_) => "rotate-stack",
            Self::MoveCycle(_) => "move-cycle",
            Self::FocusMaster => "focus-master",
            Self::CenterWindow => "center-window",
            Self::CenterVisibleColumns => "center-visible-columns",
            Self::SetFloatingGeometry(_) => "set-floating-geometry",
            Self::ConsumeOrExpel(_) => "consume-or-expel",
            Self::GroupToggle => "group-toggle",
            Self::GroupLockToggle => "group-lock-toggle",
            Self::TabBar(_) => "tab-bar",
            Self::GroupJoin(_) => "group-join",
            Self::GroupLeave => "group-leave",
            Self::Tab(_) => "tab",
            Self::TabMove(_) => "tab-move",
            Self::MoveColumn(_) => "move-column",
            Self::FocusColumn(_) => "focus-column",
            Self::StripStep(_) => "strip-step",
            Self::SetColumnWidth(_) => "set-column-width",
            Self::CycleColumnWidth(_) => "cycle-column-width",
            Self::CycleMemberSize(_) => "cycle-member-size",
            Self::ResetMemberSize => "reset-member-size",
            Self::ToggleFullWidth => "toggle-full-width",
            Self::ExpandColumn => "expand-column",
            Self::MoveFloating(_, _) => "move-floating",
            Self::GrowFloatingToEdge(_) => "grow-floating-to-edge",
            Self::ResizeFloating(_, _) => "resize-floating",
            Self::CycleLayout(_) => "cycle-layout",
            Self::ResetLayout(_) => "reset-layout",
            Self::ChangeGaps(_, ResizeDirection::Grow) => "gaps-grow",
            Self::ChangeGaps(_, ResizeDirection::Shrink) => "gaps-shrink",
            Self::ToggleGaps => "toggle-gaps",
            Self::CycleMasterPosition(_) => "cycle-master-position",
            Self::ChangeMasterCount(sweets_config::MasterCountChange::Add) => "add-master",
            Self::ChangeMasterCount(sweets_config::MasterCountChange::Remove) => "remove-master",
            Self::SetLayout(_) => "set-layout",
            Self::FocusDirection(_) => "focus-direction",
            Self::FocusOrWorkspace(_) => "focus-or-workspace",
            Self::FocusOutputTarget(_) => "focus-output-target",
            Self::FocusOutput(_) => "focus-output",
            Self::FocusOutputCycle(_) => "focus-output-cycle",
            Self::SwapWorkspaceOutput(_) => "workspace-swap-output",
            Self::SwapWorkspaceOutputCycle(_) => "workspace-swap-output-cycle",
            Self::MoveDirection(_) => "move-direction",
            Self::MoveOrWorkspace(..) => "move-or-workspace",
            Self::MoveToOutput(_) => "move-to-output",
            Self::MoveToOutputTarget(_) => "move-to-output-target",
            Self::MoveToOutputCycle(_) => "move-to-output-cycle",
            Self::MoveToOutputKeepNumber(_) => "move-to-output-keep-number",
            Self::MoveToOutputCycleKeepNumber(_) => "move-to-output-cycle-keep-number",
            Self::MoveToWorkspace(..) => "move-to-workspace",
            Self::MoveColumnToWorkspace(..) => "move-column-to-workspace",
            Self::MoveColumnToOutput(_) => "move-column-to-output",
            Self::MoveToRelativeWorkspace(..) => "move-to-relative-workspace",
            Self::Quit { .. } => "quit",
            Self::ReloadConfig => "reload-config",
            Self::DismissError => "dismiss-error",
            Self::ShowBindings => "show-bindings",
            Self::HideCursor => "hide-cursor",
            Self::ShowCursor => "show-cursor",
            Self::SetBindingMode(_) => "binding-mode",
            Self::ResizeFocused(_, _) => "resize-focused",
            Self::SwitchWorkspace { .. } => "switch-workspace",
            Self::SwitchToEmptyWorkspace => "switch-empty-workspace",
            Self::MoveToEmptyWorkspace(_) => "move-to-empty-workspace",
            Self::SwitchRelativeWorkspace(_) => "switch-relative-workspace",
            Self::ToggleFloating => "toggle-floating",
            Self::ToggleAllFloating => "toggle-all-floating",
            Self::ToggleOpenAsFloating => "toggle-open-as-floating",
            Self::RaiseFloating => "raise-floating",
            Self::LowerFloating => "lower-floating",
            Self::ToggleStacking(_) => "toggle-stacking",
            Self::ToggleOpacity => "toggle-opacity",
            Self::ToggleOverview(_) => "toggle-overview",
            Self::ToggleOverviewHints => "toggle-overview-hints",
            Self::OverviewHintKey(_) => "overview-hint-key",
            Self::ToggleGamingMode => "toggle-gaming-mode",
            Self::ToggleDebugDamage => "toggle-debug-damage",
            Self::MonitorPower(..) => "monitor-power",
            Self::TogglePin => "toggle-pin",
            Self::Scratchpad { action, .. } => action.name(),
            Self::ToggleSpecialWorkspace { .. } => "special-toggle",
            Self::SwitchToPreviousWorkspace => "workspace-previous",
            Self::MoveToSpecialWorkspace(_) => "special-move",
            Self::SelectSpecialWorkspace { .. } => "special-select",
            Self::ToggleFullscreen => "toggle-fullscreen",
            Self::ToggleWindowedFullscreen => "toggle-windowed-fullscreen",
            Self::ToggleMaximize => "toggle-maximize",
            Self::Minimize => "minimize",
            Self::RestoreMinimized => "restore-minimized",
            Self::ToggleShortcutsInhibit => "toggle-shortcuts-inhibit",
            Self::ToggleInput(_) => "toggle-input",
            Self::SetKeyboardLayout(_) => "keyboard-layout",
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
    /// original shared list; later members begin at index one
    remaining: Option<Arc<[Action]>>,
    pub(crate) lock_authority: LockAuthority,
    pub(crate) paired: Option<PairedDispatch>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum PairedDispatch {
    Press(Rc<Cell<bool>>),
    Release(Rc<Cell<bool>>),
}

impl DispatchedAction {
    pub(crate) fn denied(action: Action) -> Self {
        Self {
            action,
            remaining: None,
            lock_authority: LockAuthority::Deny,
            paired: None,
        }
    }

    fn allowed(action: Action) -> Self {
        Self {
            action,
            remaining: None,
            lock_authority: LockAuthority::Allow,
            paired: None,
        }
    }

    fn from_actions(actions: Arc<[Action]>, locked: bool) -> Option<Self> {
        let action = actions.first()?.clone();
        Some(Self {
            action,
            remaining: (actions.len() > 1).then_some(actions),
            paired: None,
            lock_authority: if locked {
                LockAuthority::Allow
            } else {
                LockAuthority::Deny
            },
        })
    }

    pub(crate) fn log_name(&self) -> &'static str {
        if self.remaining.is_none() {
            self.action.log_name()
        } else {
            "actions"
        }
    }

    pub(crate) fn remaining(&self) -> &[Action] {
        self.remaining.as_ref().map_or(&[], |actions| &actions[1..])
    }

    pub(crate) fn for_each_member(self, mut emit: impl FnMut(Action)) {
        emit(self.action);
        if let Some(actions) = self.remaining {
            for action in actions.iter().skip(1) {
                emit(action.clone());
            }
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
    PanStrip,
    Resize {
        keep_aspect: bool,
        mode: sweets_config::ResizeMode,
    },
}

/// what one binding runs when it matches
#[derive(Clone, Debug, Eq, PartialEq)]
enum BoundAction {
    Queued(Arc<[Action]>),
    Grab(GrabRequest),
}

/// what a mouse-button binding resolved to
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ButtonMatch {
    Grab(GrabRequest),
    Action(DispatchedAction),
    /// the binding ran too recently. The press is consumed and does nothing
    CoolingDown,
}

/// one complete binding set: the default set, or one declared mode
#[derive(Default)]
struct ModeTrie {
    name: Option<Arc<str>>,
    unmatched: BindingModeUnmatched,
    nodes: Vec<ShortcutNode>,
    extra_keysyms: HashMap<(BindingLayout, u32), (BindingModifiers, usize)>,
    extra_keycodes: HashMap<u32, (BindingModifiers, usize)>,
    scroll_modifiers: Vec<ScrollModifiers>,
    desktop_root: usize,
    release_keysyms: HashSet<(BindingLayout, u32)>,
    release_keycodes: HashSet<u32>,
    uses_current_layout: bool,
}

enum SuppressedKey {
    Binding,
    Hold,
    Paired(PairedRelease),
    PairedReleased,
}

impl SuppressedKey {
    fn finish_pair(&mut self) -> Option<DispatchedAction> {
        if !matches!(self, Self::Paired(_)) {
            return None;
        }
        let Self::Paired(release) = std::mem::replace(self, Self::PairedReleased) else {
            return None;
        };
        Some(release.dispatch())
    }
}

struct PairedRelease {
    action: Action,
    press_ran: Rc<Cell<bool>>,
    device: Option<String>,
}

impl PairedRelease {
    fn dispatch(self) -> DispatchedAction {
        let mut dispatched = if matches!(self.action, Action::Spawn(_)) {
            DispatchedAction::allowed(self.action)
        } else {
            DispatchedAction::denied(self.action)
        };
        dispatched.paired = Some(PairedDispatch::Release(self.press_ran));
        dispatched
    }
}

pub(super) struct ShortcutState {
    modes: Vec<ModeTrie>,
    current: usize,
    pending: Option<PendingSequence>,
    suppressed_keys: HashMap<Keycode, SuppressedKey>,
    suppressed_buttons: HashSet<u32>,
    repeat: BindingRepeat,
    pub(super) hold: BindingHoldState,
    tap_candidate: Option<TapCandidate>,
    release_action: Option<DispatchedAction>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TapCandidate {
    pub(crate) keycode: Keycode,
    pub(crate) locked: bool,
    pub(crate) inhibited: bool,
    keysym: Option<u32>,
    current_keysym: Option<u32>,
}

impl TapCandidate {
    pub(crate) fn cancel_reason(
        self,
        rendering_active: bool,
        locked: bool,
        pointer_grabbed: bool,
        inhibited: bool,
        key_held: bool,
    ) -> Option<&'static str> {
        if !rendering_active {
            Some("session paused")
        } else if locked != self.locked {
            Some("session lock changed")
        } else if pointer_grabbed {
            Some("pointer grab")
        } else if inhibited != self.inhibited {
            Some("shortcut inhibition changed")
        } else if !key_held {
            Some("key no longer held")
        } else {
            None
        }
    }
}

/// the lock and inhibition facts a held repeat was matched under
#[derive(Clone, Copy, Debug)]
pub(crate) struct HeldRepeat {
    pub(crate) keycode: Keycode,
    pub(crate) locked: bool,
    pub(crate) allows_inhibited: bool,
}

/// what one repeat registration firing resolved to
pub(crate) enum RepeatTick {
    Stale,
    /// schedule the next tick after the interval, running the action if the
    /// binding's cooldown allowed it
    Continue(Duration, Option<DispatchedAction>),
}

/// one modifier set that owns scroll bindings, and whether any of them may run
/// while the session is locked
#[derive(Clone, Copy)]
struct ScrollModifiers {
    context: BindingContext,
    modifiers: BindingModifiers,
    allows_when_locked: bool,
}

#[derive(Default)]
struct ShortcutNode {
    children: HashMap<BindingTrigger, usize>,
    action: Option<BoundAction>,
    allows_inhibited: bool,
    allows_when_locked: bool,
    cooldown: Duration,
    last_run: Option<Instant>,
    repeats: bool,
    on_release: bool,
    hold: Option<(Duration, Arc<[Action]>)>,
    release: Option<Action>,
}

impl ShortcutNode {
    /// records a run unless the binding's cooldown refuses it
    fn try_run(&mut self, now: Instant) -> bool {
        if self
            .last_run
            .is_some_and(|last| now.saturating_duration_since(last) < self.cooldown)
        {
            return false;
        }
        self.last_run = Some(now);
        true
    }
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
    current_keysym: Option<u32>,
    virtual_terminal: Option<VirtualTerminal>,
    locked: bool,
}

const KEY_SEQUENCE_TIMEOUT: Duration = Duration::from_secs(1);

/// position of the default binding set, which is always present
const DEFAULT_MODE: usize = 0;

/// canonical modifier set a binding is matched against
/// the modifier set held right now, including XKB level shifts
pub(crate) fn binding_modifiers_for(modifiers: &ModifiersState) -> BindingModifiers {
    BindingModifiers::with_levels(
        modifiers.ctrl,
        modifiers.shift,
        modifiers.alt,
        modifiers.logo,
        modifiers.iso_level3_shift,
        modifiers.iso_level5_shift,
    )
}

pub(super) fn binding_modifiers(modifiers: &ModifiersState) -> Option<BindingModifiers> {
    Some(binding_modifiers_for(modifiers))
}

impl ShortcutState {
    pub(super) fn suppress_modal_key(&mut self, keycode: Keycode) {
        self.pending = None;
        self.hold.cancel();
        self.repeat.cancel(BindingRepeatCancel::OtherKeyPressed);
        self.suppressed_keys.insert(keycode, SuppressedKey::Binding);
    }

    pub(super) fn intercept_overview_key(
        &mut self,
        keycode: Keycode,
        state: KeyState,
        keysym: u32,
        can_close: bool,
        hint_key: Option<u32>,
    ) -> FilterResult<Option<DispatchedAction>> {
        if state == KeyState::Pressed {
            self.suppressed_keys.insert(keycode, SuppressedKey::Binding);
            if let Some(key) = hint_key {
                return FilterResult::Intercept(Some(DispatchedAction::denied(
                    Action::OverviewHintKey(key),
                )));
            }
            if can_close {
                let action = match keysym {
                    keysyms::KEY_Escape | keysyms::KEY_Return => Action::ToggleOverview(None),
                    keysyms::KEY_Left => Action::FocusDirection(Direction::Left),
                    keysyms::KEY_Right => Action::FocusDirection(Direction::Right),
                    keysyms::KEY_Up => Action::FocusDirection(Direction::Up),
                    keysyms::KEY_Down => Action::FocusDirection(Direction::Down),
                    _ => return FilterResult::Intercept(None),
                };
                return FilterResult::Intercept(Some(DispatchedAction::denied(action)));
            }
        }
        FilterResult::Intercept(None)
    }

    pub(super) fn intercept_switcher_key(
        &mut self,
        keycode: Keycode,
        state: KeyState,
        keysym: u32,
        switcher_open: bool,
    ) -> Option<DispatchedAction> {
        if !switcher_open || state != KeyState::Pressed {
            return None;
        }
        let action = match keysym {
            keysyms::KEY_Escape => Action::CancelRecentWindows,
            keysyms::KEY_Return | keysyms::KEY_KP_Enter => Action::CommitRecentWindows,
            _ => return None,
        };
        self.pending = None;
        self.hold.cancel();
        self.repeat.cancel(BindingRepeatCancel::OtherKeyPressed);
        self.suppressed_keys.insert(keycode, SuppressedKey::Binding);
        Some(DispatchedAction::denied(action))
    }

    pub(super) fn new(config: &sweets_config::Config) -> Self {
        let mut state = Self {
            modes: Vec::new(),
            current: DEFAULT_MODE,
            pending: None,
            suppressed_keys: HashMap::new(),
            suppressed_buttons: HashSet::new(),
            repeat: BindingRepeat::new(KeyRepeat::from_config(config.keyboard())),
            hold: BindingHoldState::default(),
            tap_candidate: None,
            release_action: None,
        };
        state.replace_bindings(config);
        state
    }

    /// rebuilds every set and returns to the default one. A reload is one of
    /// the three ways out of a mode whose own exit binding is wrong
    pub(super) fn replace_bindings(&mut self, config: &sweets_config::Config) {
        self.pending = None;
        self.cancel_tap_candidate();
        self.hold.cancel();
        // a held node index means nothing in the rebuilt tries
        self.repeat.cancel(BindingRepeatCancel::BindingsReplaced);
        self.current = DEFAULT_MODE;
        self.modes.clear();
        self.modes.push(build_trie(
            None,
            config.bindings(),
            BindingModeUnmatched::default(),
        ));
        for mode in config.binding_modes() {
            self.modes.push(build_trie(
                Some(Arc::from(mode.name().as_str())),
                mode.bindings(),
                mode.unmatched(),
            ));
        }
    }

    /// whether every mode position means the same mode in this configuration
    pub(super) fn keeps_mode_positions(&self, config: &sweets_config::Config) -> bool {
        self.modes
            .iter()
            .skip(1)
            .map(|mode| mode.name.as_deref())
            .eq(config
                .binding_modes()
                .iter()
                .map(|mode| Some(mode.name().as_str())))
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
        self.cancel_tap_candidate();
        self.hold.cancel();
        self.repeat.cancel(BindingRepeatCancel::ModeChanged);
        true
    }

    /// returns to the default set, whatever asked for it
    pub(super) fn reset_mode(&mut self) -> bool {
        self.set_mode(BindingModeIndex::DEFAULT)
    }

    pub(super) fn tap_candidate(&self) -> Option<TapCandidate> {
        self.tap_candidate
    }

    pub(super) fn cancel_tap_candidate(&mut self) {
        self.tap_candidate = None;
        self.release_action = None;
    }

    pub(super) fn take_release_action(&mut self) -> Option<DispatchedAction> {
        self.release_action.take()
    }

    fn resolving_mode(&self, locked: bool) -> usize {
        if locked { DEFAULT_MODE } else { self.current }
    }
}

/// builds one set's trie, reporting any binding the configuration boundary
/// should already have refused
fn build_trie(
    name: Option<Arc<str>>,
    bindings: &[sweets_config::Binding],
    unmatched: BindingModeUnmatched,
) -> ModeTrie {
    let mut trie = ModeTrie {
        name,
        unmatched,
        nodes: vec![ShortcutNode::default(), ShortcutNode::default()],
        desktop_root: 1,
        extra_keysyms: HashMap::new(),
        extra_keycodes: HashMap::new(),
        scroll_modifiers: Vec::new(),
        release_keysyms: HashSet::new(),
        release_keycodes: HashSet::new(),
        uses_current_layout: false,
    };
    for binding in bindings {
        trie.uses_current_layout |= binding.layout_dependent();
        let Some(mut action) = bound_action(binding.action()) else {
            error!("discarding an internally invalid configured action");
            continue;
        };
        if let BoundAction::Queued(actions) = &mut action
            && let Some(Action::Quit { trigger, .. }) = Arc::make_mut(actions).last_mut()
        {
            *trigger = Some(binding.display_trigger_text());
        }
        let allows_inhibited = !binding.allows_inhibiting()
            || matches!(&action, BoundAction::Queued(actions)
                if matches!(actions.as_ref(), [Action::ToggleShortcutsInhibit]));
        let allows_when_locked = binding.allows_when_locked();
        let mut node = if binding.context() == BindingContext::Desktop {
            trie.desktop_root
        } else {
            0
        };
        let mut path = vec![node];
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
        if binding.allows_extra_modifiers() {
            match binding.sequence() {
                [BindingTrigger::Key(key)] => {
                    trie.extra_keysyms
                        .insert((key.layout(), key.keysym()), (key.modifiers(), node));
                }
                [BindingTrigger::KeyCode(key)] => {
                    trie.extra_keycodes
                        .insert(key.code(), (key.modifiers(), node));
                }
                _ => error!("discarding an invalid permissive key binding"),
            }
        }
        if allows_inhibited {
            for node in path {
                trie.nodes[node].allows_inhibited = true;
            }
        }
        // only the leaf is marked
        trie.nodes[node].allows_when_locked = allows_when_locked;
        trie.nodes[node].cooldown = binding.cooldown().interval();
        trie.nodes[node].repeats = binding.repeats();
        trie.nodes[node].on_release = binding.on_release();
        trie.nodes[node].release = binding.release().and_then(|release| {
            let Some(BoundAction::Queued(actions)) = bound_action(release) else {
                error!("discarding an invalid paired release action");
                return None;
            };
            let mut action = actions.first()?.clone();
            if let Action::Quit { trigger, .. } = &mut action {
                *trigger = Some(binding.display_trigger_text());
            }
            Some(action)
        });
        trie.nodes[node].hold = binding
            .hold()
            .and_then(|hold| match bound_action(hold.action()) {
                Some(BoundAction::Queued(mut actions)) => {
                    if let Some(Action::Quit { trigger, .. }) =
                        Arc::make_mut(&mut actions).last_mut()
                    {
                        *trigger = Some(binding.display_trigger_text());
                    }
                    Some((hold.after(), actions))
                }
                _ => {
                    error!("discarding an invalid hold action");
                    None
                }
            });
        if binding.on_release() {
            match binding.sequence() {
                [BindingTrigger::Key(key)] => {
                    trie.release_keysyms.insert((key.layout(), key.keysym()));
                }
                [BindingTrigger::KeyCode(key)] => {
                    trie.release_keycodes.insert(key.code());
                }
                _ => {}
            }
        }
        if let [BindingTrigger::Scroll(scroll)] = binding.sequence() {
            trie.record_scroll_modifiers(scroll.modifiers(), allows_when_locked, binding.context());
        }
    }
    trie
}

impl ModeTrie {
    /// records that one modifier set owns a scroll binding, so an axis frame
    /// held under it is consumed whichever direction it turns
    fn record_scroll_modifiers(
        &mut self,
        modifiers: BindingModifiers,
        allows_when_locked: bool,
        context: BindingContext,
    ) {
        if let Some(existing) = self
            .scroll_modifiers
            .iter_mut()
            .find(|existing| existing.modifiers == modifiers && existing.context == context)
        {
            existing.allows_when_locked |= allows_when_locked;
            return;
        }
        self.scroll_modifiers.push(ScrollModifiers {
            context,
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
        context: BindingContext,
    ) -> bool {
        let Some(modifiers) = modifiers else {
            return false;
        };
        let Some(trie) = self.modes.get(self.resolving_mode(locked)) else {
            return false;
        };
        trie.scroll_modifiers.iter().any(|candidate| {
            if candidate.modifiers != modifiers || locked && !candidate.allows_when_locked {
                return false;
            }
            if candidate.context == BindingContext::Desktop && context != BindingContext::Desktop {
                debug!("declined a desktop scroll binding outside desktop space");
                return false;
            }
            true
        })
    }

    pub(super) fn match_scroll(
        &mut self,
        direction: ScrollDirection,
        modifiers: Option<BindingModifiers>,
        locked: bool,
        context: BindingContext,
        now: Instant,
    ) -> Option<DispatchedAction> {
        let modifiers = modifiers?;
        let mode = self.resolving_mode(locked);
        let trigger = BindingTrigger::Scroll(BindingScroll::new(modifiers, direction));
        let trie = self.modes.get_mut(mode)?;
        let node = trie.pointer_child(trigger, context)?;
        let node = trie.nodes.get_mut(node)?;
        if locked && !node.allows_when_locked {
            return None;
        }
        let BoundAction::Queued(actions) = node.action.clone()? else {
            // a grab holds the button that started it, and the configuration
            // boundary refuses one on any other trigger
            error!("discarding an internally invalid configured scroll binding");
            return None;
        };
        if !node.try_run(now) {
            return None;
        }
        self.dispatched(actions, locked)
    }

    /// resolves one pointer-button press, and records the button so its release
    /// is swallowed rather than reaching the client as an unmatched press
    pub(super) fn match_button(
        &mut self,
        button: u32,
        modifiers: Option<BindingModifiers>,
        locked: bool,
        context: BindingContext,
        over_tab: bool,
        now: Instant,
    ) -> Option<ButtonMatch> {
        let modifiers = modifiers?;
        let mode = self.resolving_mode(locked);
        let trigger = BindingTrigger::Button(BindingButton::new(modifiers, button));
        let trie = self.modes.get_mut(mode)?;
        let node = trie.pointer_child(trigger, context)?;
        let node = trie.nodes.get_mut(node)?;
        if locked && !node.allows_when_locked {
            return None;
        }
        // tab chrome keeps its own button actions except for an explicit strip pan
        if over_tab && node.action != Some(BoundAction::Grab(GrabRequest::PanStrip)) {
            return None;
        }
        match node.action.clone()? {
            BoundAction::Grab(request) => Some(ButtonMatch::Grab(request)),
            BoundAction::Queued(actions) => {
                let runs = node.try_run(now);
                self.suppressed_buttons.insert(button);
                if !runs {
                    return Some(ButtonMatch::CoolingDown);
                }
                self.dispatched(actions, locked).map(ButtonMatch::Action)
            }
        }
    }

    /// whether this release completes a press Sweets already consumed
    pub(super) fn suppress_button(&mut self, button: u32) {
        self.suppressed_buttons.insert(button);
    }

    pub(super) fn button_is_suppressed(&self, button: u32) -> bool {
        self.suppressed_buttons.contains(&button)
    }

    pub(super) fn release_suppressed_button(&mut self, button: u32) -> bool {
        self.suppressed_buttons.remove(&button)
    }

    fn dispatched(&self, actions: Arc<[Action]>, locked: bool) -> Option<DispatchedAction> {
        DispatchedAction::from_actions(actions, locked)
    }

    pub(super) fn clear_suppressed_input(&mut self) {
        self.pending = None;
        self.cancel_tap_candidate();
        self.hold.cancel();
        self.repeat.cancel(BindingRepeatCancel::InputCleared);
        self.suppressed_keys
            .retain(|_, key| matches!(key, SuppressedKey::PairedReleased));
        self.suppressed_buttons.clear();
    }

    pub(super) fn cancel_pending_sequence(&mut self) {
        self.pending = None;
    }

    pub(super) fn set_paired_press_device(
        &mut self,
        key: Keycode,
        device: impl FnOnce() -> String,
    ) {
        if let Some(SuppressedKey::Paired(release)) = self.suppressed_keys.get_mut(&key)
            && release.device.is_none()
        {
            release.device = Some(device());
        }
    }

    pub(super) fn finish_paired_key(&mut self, key: Keycode) -> Option<DispatchedAction> {
        let action = self.suppressed_keys.get_mut(&key)?.finish_pair()?;
        self.cancel_repeat_for_key(key);
        Some(action)
    }

    pub(super) fn retire_paired_release(&mut self, key: Keycode) -> bool {
        if matches!(
            self.suppressed_keys.get(&key),
            Some(SuppressedKey::PairedReleased)
        ) {
            self.suppressed_keys.remove(&key);
            return true;
        }
        false
    }

    pub(super) fn finish_paired_inputs(
        &mut self,
        device: Option<&str>,
    ) -> Vec<(Keycode, DispatchedAction)> {
        let releases: Vec<_> = self
            .suppressed_keys
            .iter_mut()
            .filter_map(|(key, held)| match held {
                SuppressedKey::Paired(release)
                    if device.is_none() || release.device.as_deref() == device =>
                {
                    held.finish_pair().map(|action| (*key, action))
                }
                _ => None,
            })
            .collect();
        for (key, _) in &releases {
            self.cancel_repeat_for_key(*key);
        }
        releases
    }

    fn cancel_repeat_for_key(&mut self, key: Keycode) {
        if self.repeat.held().is_some_and(|held| held.keycode == key) {
            self.repeat.cancel(BindingRepeatCancel::Released);
        }
    }

    pub(super) fn held_repeat(&self) -> Option<HeldRepeat> {
        self.repeat.held().map(|held| HeldRepeat {
            keycode: held.keycode,
            locked: held.locked,
            allows_inhibited: held.allows_inhibited,
        })
    }

    pub(super) fn cancel_repeat(&mut self, reason: BindingRepeatCancel) -> bool {
        self.repeat.cancel(reason)
    }

    pub(super) fn replace_key_repeat(&mut self, key_repeat: KeyRepeat) {
        self.repeat.replace_key_repeat(key_repeat);
    }

    pub(super) fn take_repeat_timer_update(&mut self) -> BindingRepeatTimerUpdate {
        self.repeat.take_update()
    }

    /// runs the held binding once more, unless its cooldown refuses it
    pub(super) fn repeat_tick(&mut self, revision: u64, now: Instant) -> RepeatTick {
        let Some((held, interval)) = self.repeat.tick(revision) else {
            return RepeatTick::Stale;
        };
        let node = self
            .modes
            .get_mut(held.mode)
            .and_then(|trie| trie.nodes.get_mut(held.node));
        let Some(node) = node else {
            // every rebuild and mode change cancels first, so this is unreachable
            error!("stopped a binding repeat whose trie node no longer exists");
            self.repeat.cancel(BindingRepeatCancel::BindingsReplaced);
            return RepeatTick::Stale;
        };
        let Some(BoundAction::Queued(actions)) = node.action.clone() else {
            error!("stopped a binding repeat on a node without a queued action");
            self.repeat.cancel(BindingRepeatCancel::BindingsReplaced);
            return RepeatTick::Stale;
        };
        if !node.try_run(now) {
            trace!(keycode = ?held.keycode, "skipped a binding repeat inside its cooldown");
            return RepeatTick::Continue(interval, None);
        }
        RepeatTick::Continue(interval, self.dispatched(actions, held.locked))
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
        let current_keysym = self
            .modes
            .get(self.resolving_mode(false))
            .filter(|trie| trie.uses_current_layout)
            .and_then(|_| current_keysym(&keysym));
        let raw_keysym = keysym
            .raw_latin_sym_or_raw_current_sym()
            .map(|keysym| keysym.raw());
        self.filter_event(
            ShortcutEvent {
                keycode,
                state: key_state,
                modifiers: active_modifiers,
                keysym: raw_keysym,
                current_keysym,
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
        let current_keysym = self
            .modes
            .get(DEFAULT_MODE)
            .filter(|trie| trie.uses_current_layout)
            .and_then(|_| current_keysym(&keysym));
        let raw_keysym = keysym
            .raw_latin_sym_or_raw_current_sym()
            .map(|keysym| keysym.raw());
        self.filter_event(
            ShortcutEvent {
                keycode,
                state: key_state,
                modifiers: active_modifiers,
                keysym: raw_keysym,
                current_keysym,
                virtual_terminal: VirtualTerminal::from_keysym(keysym.modified_sym().raw()),
                locked: true,
            },
            false,
            Instant::now(),
        )
    }

    fn filter_event(
        &mut self,
        event: ShortcutEvent,
        inhibited: bool,
        now: Instant,
    ) -> FilterResult<Option<DispatchedAction>> {
        let keycode = event.keycode;
        let locked = event.locked;
        let keysym = event.keysym;
        let current_keysym = event.current_keysym;
        let pressed = event.state == KeyState::Pressed;
        let result = self.filter_key(event, inhibited, now);
        if pressed {
            self.tap_candidate = (matches!(&result, FilterResult::Forward)
                && self
                    .modes
                    .get(self.resolving_mode(locked))
                    .is_some_and(|mode| {
                        mode.release_keycodes.contains(&keycode.raw())
                            || keysym.is_some_and(|sym| {
                                mode.release_keysyms
                                    .contains(&(BindingLayout::LatinFallback, sym))
                            })
                            || current_keysym.is_some_and(|sym| {
                                mode.release_keysyms
                                    .contains(&(BindingLayout::Current, sym))
                            })
                    }))
            .then_some(TapCandidate {
                keycode,
                locked,
                inhibited,
                keysym,
                current_keysym,
            });
        }
        result
    }

    fn filter_key(
        &mut self,
        mut event: ShortcutEvent,
        inhibited: bool,
        now: Instant,
    ) -> FilterResult<Option<DispatchedAction>> {
        let hold_action = self.hold.key(
            event.keycode,
            event.state,
            event.modifiers,
            event.locked,
            inhibited,
            now,
        );
        if event.state == KeyState::Pressed
            && matches!(
                self.suppressed_keys.get(&event.keycode),
                Some(
                    SuppressedKey::Hold | SuppressedKey::Paired(_) | SuppressedKey::PairedReleased
                )
            )
        {
            return FilterResult::Intercept(None);
        }
        if event.state == KeyState::Released {
            self.cancel_repeat_for_key(event.keycode);
            if let Some(held) = self.suppressed_keys.remove(&event.keycode) {
                if self
                    .tap_candidate
                    .is_some_and(|tap| tap.keycode == event.keycode)
                {
                    self.cancel_tap_candidate();
                    self.hold.cancel();
                }
                return FilterResult::Intercept(match held {
                    SuppressedKey::Paired(release) => Some(release.dispatch()),
                    _ => hold_action.and_then(|dispatch| self.dispatch_hold(dispatch, now)),
                });
            }
            if let Some(tap) = self
                .tap_candidate
                .filter(|tap| tap.keycode == event.keycode)
            {
                self.tap_candidate = None;
                if tap.locked == event.locked && tap.inhibited == inhibited {
                    event.keysym = tap.keysym;
                    event.current_keysym = tap.current_keysym;
                    self.run_release_binding(&event, inhibited, now);
                }
            }
        }
        if event.state != KeyState::Pressed {
            return FilterResult::Forward;
        }
        // like keyboard repeat, a new press ends whatever key was repeating
        self.repeat.cancel(BindingRepeatCancel::OtherKeyPressed);
        if let Some(virtual_terminal) = event.virtual_terminal {
            self.pending = None;
            self.suppressed_keys
                .insert(event.keycode, SuppressedKey::Binding);
            return FilterResult::Intercept(Some(DispatchedAction::allowed(Action::ChangeVt(
                virtual_terminal,
            ))));
        }

        let mode = self.resolving_mode(event.locked);
        // a mode change and a lock both clear the pending sequence, so a
        // retained node always indexes the set now resolving
        let Some(trie) = self.modes.get(mode) else {
            return FilterResult::Forward;
        };
        let nodes = trie.nodes.as_slice();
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
        let Some(child) = key_child(
            trie,
            starting_node,
            event.modifiers,
            event.keycode,
            event.keysym,
            event.current_keysym,
        ) else {
            return self.consume_mismatch(&event, starting_node, inhibited);
        };
        let Some(child_node) = nodes.get(child) else {
            return self.consume_mismatch(&event, starting_node, inhibited);
        };
        if inhibited && !child_node.allows_inhibited {
            return self.consume_mismatch(&event, starting_node, inhibited);
        }
        if event.locked && !child_node.allows_when_locked {
            return self.consume_mismatch(&event, starting_node, inhibited);
        }

        if child_node.action.is_some() {
            if child_node.on_release {
                self.pending = None;
                return FilterResult::Forward;
            }
            return self.run_key_binding(&event, mode, child, inhibited, now);
        }
        if child_node.children.is_empty() {
            error!("discarding an internally incomplete configured key sequence");
            return self.consume_mismatch(&event, starting_node, inhibited);
        }

        self.pending = Some(PendingSequence {
            node: child,
            deadline: now + KEY_SEQUENCE_TIMEOUT,
        });
        self.suppressed_keys
            .insert(event.keycode, SuppressedKey::Binding);
        FilterResult::Intercept(None)
    }

    /// runs a release leaf beside the forwarded key release, never consuming it
    fn run_release_binding(&mut self, event: &ShortcutEvent, inhibited: bool, now: Instant) {
        let mode = self.resolving_mode(event.locked);
        let Some(node) = self.modes.get_mut(mode).and_then(|trie| {
            let child = exact_key_child(
                &trie.nodes,
                0,
                event.modifiers,
                event.keycode,
                event.keysym,
                event.current_keysym,
            )?;
            trie.nodes.get_mut(child)
        }) else {
            return;
        };
        if !node.on_release
            || (event.locked && !node.allows_when_locked)
            || (inhibited && !node.allows_inhibited)
        {
            return;
        }
        let Some(BoundAction::Queued(actions)) = node.action.clone() else {
            error!("discarding an invalid release binding action");
            return;
        };
        if !node.try_run(now) {
            debug!(keycode = ?event.keycode, "declined a release binding inside its cooldown");
            return;
        }
        self.release_action = self.dispatched(actions, event.locked);
    }

    /// runs a matched key leaf and starts its repeat when it asked for one
    fn run_key_binding(
        &mut self,
        event: &ShortcutEvent,
        mode: usize,
        node_index: usize,
        inhibited: bool,
        now: Instant,
    ) -> FilterResult<Option<DispatchedAction>> {
        self.pending = None;
        self.suppressed_keys
            .insert(event.keycode, SuppressedKey::Binding);
        let Some(node) = self
            .modes
            .get_mut(mode)
            .and_then(|trie| trie.nodes.get_mut(node_index))
        else {
            return FilterResult::Intercept(None);
        };
        let Some(BoundAction::Queued(actions)) = node.action.clone() else {
            // a grab holds the button that started it, and the configuration
            // boundary refuses one on a key binding
            error!("discarding an internally invalid configured key binding");
            return FilterResult::Intercept(None);
        };
        if let Some((after, long)) = &node.hold {
            self.suppressed_keys
                .insert(event.keycode, SuppressedKey::Hold);
            self.hold.start(PendingHold {
                mode,
                node: node_index,
                context: TapCandidate {
                    keycode: event.keycode,
                    locked: false,
                    inhibited,
                    keysym: event.keysym,
                    current_keysym: event.current_keysym,
                },
                modifiers: event.modifiers,
                deadline: now + *after,
                short: actions,
                long: long.clone(),
            });
            return FilterResult::Intercept(None);
        }
        let runs = node.try_run(now);
        let held = (node.repeats && (runs || node.release.is_none())).then_some(HeldBinding {
            keycode: event.keycode,
            mode,
            node: node_index,
            locked: event.locked,
            allows_inhibited: node.allows_inhibited,
        });
        if let Some(held) = held {
            self.repeat.start(held);
        }
        if !runs {
            debug!(keycode = ?event.keycode, "declined a key binding inside its cooldown");
            return FilterResult::Intercept(None);
        }
        let release = node.release.clone();
        let dispatched = DispatchedAction::from_actions(actions, event.locked).map(|mut press| {
            if let Some(action) = release {
                let press_ran = Rc::new(Cell::new(false));
                press.paired = Some(PairedDispatch::Press(press_ran.clone()));
                self.suppressed_keys.insert(
                    event.keycode,
                    SuppressedKey::Paired(PairedRelease {
                        action,
                        press_ran,
                        device: None,
                    }),
                );
            }
            press
        });
        FilterResult::Intercept(dispatched)
    }

    fn consume_mismatch(
        &mut self,
        event: &ShortcutEvent,
        starting_node: usize,
        inhibited: bool,
    ) -> FilterResult<Option<DispatchedAction>> {
        self.pending = None;
        if starting_node != 0 {
            self.suppressed_keys
                .insert(event.keycode, SuppressedKey::Binding);
            return FilterResult::Intercept(None);
        }
        if inhibited
            || event.locked
            || event
                .keysym
                .is_some_and(|sym| Keysym::new(sym).is_modifier_key())
        {
            return FilterResult::Forward;
        }
        let policy = self
            .modes
            .get(self.current)
            .map_or(BindingModeUnmatched::default(), |mode| mode.unmatched);
        if policy == BindingModeUnmatched::Forward {
            return FilterResult::Forward;
        }
        self.suppressed_keys
            .insert(event.keycode, SuppressedKey::Binding);
        debug!(mode = self.mode_name(), ?policy, keycode = ?event.keycode, "consumed unmatched binding-mode key");
        FilterResult::Intercept(
            (policy == BindingModeUnmatched::Exit).then(|| {
                DispatchedAction::denied(Action::SetBindingMode(BindingModeIndex::DEFAULT))
            }),
        )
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
    if let BindingAction::Actions(members) = action {
        if members.is_empty() {
            return None;
        }
        let actions = members
            .iter()
            .map(action_from_binding)
            .collect::<Option<Vec<_>>>()?;
        return Some(BoundAction::Queued(actions.into()));
    }
    if let BindingAction::MoveWindow = action {
        return Some(BoundAction::Grab(GrabRequest::Move));
    }
    if let BindingAction::PanStrip = action {
        return Some(BoundAction::Grab(GrabRequest::PanStrip));
    }
    if let BindingAction::ResizeWindow { keep_aspect, mode } = action {
        return Some(BoundAction::Grab(GrabRequest::Resize {
            keep_aspect: *keep_aspect,
            mode: *mode,
        }));
    }
    let action = match action {
        BindingAction::Actions(_) => return None,
        BindingAction::Noop => Action::Noop,
        BindingAction::Spawn(command) => Action::Spawn(command.clone()),
        BindingAction::LaunchTerminal => Action::LaunchTerminal,
        BindingAction::Close => Action::Close,
        BindingAction::CloseRecentSelection => Action::CloseRecentSelection,
        BindingAction::ForceClose => Action::ForceClose,
        BindingAction::Quit(mode) => Action::Quit {
            mode: *mode,
            trigger: None,
        },
        BindingAction::ReloadConfig => Action::ReloadConfig,
        BindingAction::DismissError => Action::DismissError,
        BindingAction::ShowBindings => Action::ShowBindings,
        BindingAction::HideCursor => Action::HideCursor,
        BindingAction::ShowCursor => Action::ShowCursor,
        BindingAction::SetMode(index) => Action::SetBindingMode(*index),
        BindingAction::ToggleShortcutsInhibit => Action::ToggleShortcutsInhibit,
        BindingAction::ToggleInput(selector) => Action::ToggleInput(selector.clone()),
        BindingAction::SetKeyboardLayout(target) => Action::SetKeyboardLayout(*target),
        BindingAction::ToggleFloating => Action::ToggleFloating,
        BindingAction::ToggleAllFloating => Action::ToggleAllFloating,
        BindingAction::ToggleOpenAsFloating => Action::ToggleOpenAsFloating,
        BindingAction::RaiseFloating => Action::RaiseFloating,
        BindingAction::LowerFloating => Action::LowerFloating,
        BindingAction::ToggleStacking(stacking) => Action::ToggleStacking(*stacking),
        BindingAction::ToggleOpacity => Action::ToggleOpacity,
        BindingAction::ToggleOverview(style) => Action::ToggleOverview(*style),
        BindingAction::ToggleOverviewHints => Action::ToggleOverviewHints,
        BindingAction::ToggleGamingMode => Action::ToggleGamingMode,
        BindingAction::ToggleDebugDamage => Action::ToggleDebugDamage,
        BindingAction::MonitorPower(power, target) => Action::MonitorPower(*power, target.clone()),
        BindingAction::TogglePin => Action::TogglePin,
        BindingAction::Scratchpad { name, action } => Action::Scratchpad {
            name: name.clone(),
            action: *action,
        },
        BindingAction::ToggleSpecialWorkspace { name, spawn } => Action::ToggleSpecialWorkspace {
            name: name.clone(),
            spawn: spawn.clone(),
        },
        BindingAction::SwitchToPreviousWorkspace => Action::SwitchToPreviousWorkspace,
        BindingAction::SwitchRelativeWorkspace(direction) => {
            Action::SwitchRelativeWorkspace(runtime_cycle(*direction))
        }
        BindingAction::MoveToRelativeWorkspace(direction, follow) => {
            Action::MoveToRelativeWorkspace(runtime_cycle(*direction), *follow)
        }
        BindingAction::MoveToSpecialWorkspace(name) => Action::MoveToSpecialWorkspace(name.clone()),
        BindingAction::SelectSpecialWorkspace { name, action } => Action::SelectSpecialWorkspace {
            name: name.clone(),
            action: *action,
        },
        BindingAction::ToggleFullscreen => Action::ToggleFullscreen,
        BindingAction::ToggleWindowedFullscreen => Action::ToggleWindowedFullscreen,
        BindingAction::ToggleMaximize => Action::ToggleMaximize,
        BindingAction::Minimize => Action::Minimize,
        BindingAction::RestoreMinimized => Action::RestoreMinimized,
        BindingAction::FocusLast(selection) => Action::FocusLast(*selection),
        BindingAction::FocusWindowMode(mode) => Action::FocusWindowMode(*mode),
        BindingAction::RecentWindows {
            direction,
            selection,
        } => Action::RecentWindows(runtime_cycle(*direction), *selection),
        BindingAction::FocusUrgent(fallback) => Action::FocusUrgent(*fallback),
        BindingAction::FocusWindow { matcher, spawn } => Action::FocusWindow {
            matcher: Arc::clone(matcher),
            spawn: spawn.clone(),
        },
        BindingAction::SwapWithMaster => Action::SwapWithMaster,
        BindingAction::RotateStack(direction) => Action::RotateStack(runtime_cycle(*direction)),
        BindingAction::MoveCycle(direction) => Action::MoveCycle(runtime_cycle(*direction)),
        BindingAction::FocusMaster => Action::FocusMaster,
        BindingAction::CenterWindow => Action::CenterWindow,
        BindingAction::CenterVisibleColumns => Action::CenterVisibleColumns,
        BindingAction::SetFloatingGeometry(preset) => {
            Action::SetFloatingGeometry(Arc::clone(preset))
        }
        BindingAction::ConsumeOrExpel(side) => Action::ConsumeOrExpel(runtime_side(*side)),
        BindingAction::MoveColumn(side) => {
            Action::MoveColumn(ColumnMove::Step(runtime_side(*side)))
        }
        BindingAction::MoveColumnTo(target) => Action::MoveColumn(ColumnMove::To(*target)),
        BindingAction::FocusColumn(target) => Action::FocusColumn(*target),
        BindingAction::StripStep(direction) => Action::StripStep(*direction),
        BindingAction::SetColumnWidth(width) => Action::SetColumnWidth(*width),
        BindingAction::CycleMemberSize(direction) => {
            Action::CycleMemberSize(runtime_cycle(*direction))
        }
        BindingAction::ResetMemberSize => Action::ResetMemberSize,
        BindingAction::CycleColumnWidth(direction) => {
            Action::CycleColumnWidth(runtime_cycle(*direction))
        }
        BindingAction::ToggleFullWidth => Action::ToggleFullWidth,
        BindingAction::GroupToggle => Action::GroupToggle,
        BindingAction::GroupLockToggle => Action::GroupLockToggle,
        BindingAction::TabBar(action) => Action::TabBar(*action),
        BindingAction::GroupJoin(direction) => Action::GroupJoin(runtime_direction(*direction)),
        BindingAction::GroupLeave => Action::GroupLeave,
        BindingAction::Tab(selection) => Action::Tab(match selection {
            sweets_config::TabSelection::Index(index) => {
                crate::desktop::TabSelection::Index(*index)
            }
            sweets_config::TabSelection::Cycle(direction) => {
                crate::desktop::TabSelection::Cycle(runtime_cycle(*direction))
            }
        }),
        BindingAction::TabMove(direction) => Action::TabMove(runtime_cycle(*direction)),
        BindingAction::ExpandColumn => Action::ExpandColumn,
        BindingAction::FocusCycle(direction) => Action::FocusCycle(runtime_cycle(*direction)),
        BindingAction::CycleLayout(direction) => Action::CycleLayout(runtime_cycle(*direction)),
        BindingAction::ResetLayout(scope) => Action::ResetLayout(match scope {
            ConfigLayoutResetScope::Current => LayoutResetScope::Current,
            ConfigLayoutResetScope::All => LayoutResetScope::All,
        }),
        BindingAction::ChangeGaps { target, direction } => {
            Action::ChangeGaps(*target, runtime_resize(*direction))
        }
        BindingAction::ToggleGaps => Action::ToggleGaps,
        BindingAction::CycleMasterPosition(direction) => {
            Action::CycleMasterPosition(runtime_cycle(*direction))
        }
        BindingAction::ChangeMasterCount(change) => Action::ChangeMasterCount(*change),
        BindingAction::SetLayout(layout) => Action::SetLayout(*layout),
        BindingAction::FocusDirection(direction) => {
            Action::FocusDirection(runtime_direction(*direction))
        }
        BindingAction::FocusOrWorkspace(direction) => {
            Action::FocusOrWorkspace(runtime_direction(*direction))
        }
        BindingAction::FocusOutputTarget(selector) => Action::FocusOutputTarget(selector.clone()),
        BindingAction::FocusOutput(direction) => Action::FocusOutput(runtime_direction(*direction)),
        BindingAction::FocusOutputCycle(direction) => {
            Action::FocusOutputCycle(runtime_cycle(*direction))
        }
        BindingAction::SwapWorkspaceOutput(direction) => {
            Action::SwapWorkspaceOutput(runtime_direction(*direction))
        }
        BindingAction::SwapWorkspaceOutputCycle(direction) => {
            Action::SwapWorkspaceOutputCycle(runtime_cycle(*direction))
        }
        BindingAction::MoveDirection(direction) => {
            Action::MoveDirection(runtime_direction(*direction))
        }
        BindingAction::MoveOrWorkspace(direction, follow) => {
            Action::MoveOrWorkspace(runtime_direction(*direction), *follow)
        }
        BindingAction::MoveToOutput(direction) => {
            Action::MoveToOutput(runtime_direction(*direction))
        }
        BindingAction::MoveToOutputTarget(selector) => Action::MoveToOutputTarget(selector.clone()),
        BindingAction::MoveToOutputCycle(direction) => {
            Action::MoveToOutputCycle(runtime_cycle(*direction))
        }
        BindingAction::MoveToOutputKeepNumber(direction) => {
            Action::MoveToOutputKeepNumber(runtime_direction(*direction))
        }
        BindingAction::MoveToOutputCycleKeepNumber(direction) => {
            Action::MoveToOutputCycleKeepNumber(runtime_cycle(*direction))
        }
        BindingAction::SwitchWorkspace { number, spawn } => Action::SwitchWorkspace {
            workspace: WorkspaceId::from_number(*number)?,
            spawn: spawn.clone(),
        },
        BindingAction::SwitchToEmptyWorkspace => Action::SwitchToEmptyWorkspace,
        BindingAction::MoveToEmptyWorkspace(follow) => Action::MoveToEmptyWorkspace(*follow),
        BindingAction::MoveColumnToWorkspace(number, follow) => {
            Action::MoveColumnToWorkspace(WorkspaceId::from_number(*number)?, *follow)
        }
        BindingAction::MoveColumnToOutput(target) => Action::MoveColumnToOutput(target.clone()),
        BindingAction::MoveToWorkspace(number, follow) => {
            Action::MoveToWorkspace(WorkspaceId::from_number(*number)?, *follow)
        }
        BindingAction::ResizeFocused { axis, direction } => {
            Action::ResizeFocused(runtime_axis(*axis), runtime_resize(*direction))
        }
        BindingAction::MoveFloating(direction) => Action::MoveFloating(
            runtime_direction(*direction),
            crate::desktop::FloatingMove::Step,
        ),
        BindingAction::MoveFloatingToEdge(direction) => Action::MoveFloating(
            runtime_direction(*direction),
            crate::desktop::FloatingMove::Edge,
        ),
        BindingAction::GrowFloatingToEdge(direction) => {
            Action::GrowFloatingToEdge(runtime_direction(*direction))
        }
        BindingAction::ResizeFloating { axis, direction } => {
            Action::ResizeFloating(runtime_axis(*axis), runtime_resize(*direction))
        }
        // both are answered above, before any queued action is built
        BindingAction::MoveWindow
        | BindingAction::ResizeWindow { .. }
        | BindingAction::PanStrip => {
            return None;
        }
    };
    Some(BoundAction::Queued(Arc::from([action])))
}

/// converts a configuration action that can run through the queued path
pub(crate) fn action_from_binding(action: &BindingAction) -> Option<Action> {
    match bound_action(action)? {
        BoundAction::Queued(actions) if actions.len() == 1 => actions.first().cloned(),
        BoundAction::Queued(_) => None,
        BoundAction::Grab(_) => None,
    }
}

/// converts a discrete corner or gesture list to the ordinary queued path
pub(crate) fn dispatched_from_binding(action: &BindingAction) -> Option<DispatchedAction> {
    let BoundAction::Queued(actions) = bound_action(action)? else {
        return None;
    };
    DispatchedAction::from_actions(actions, false)
}

fn runtime_cycle(direction: ConfigCycleDirection) -> CycleDirection {
    direction.into()
}

fn runtime_direction(direction: ConfigDirection) -> Direction {
    direction.into()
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

    #[test]
    fn keycode_edge_precedes_symbol_edge_and_matches_without_a_symbol() {
        let config = sweets_config::load_source(
            Path::new("/test/physical.lua"),
            br#"
                sweets.bind("Ctrl+h", "close")
                sweets.bind("Ctrl+code:43", "reload")
            "#,
        )
        .expect("keycode and symbol bindings may coexist");
        let mut shortcuts = ShortcutState::new(&config);
        let ctrl = Some(BindingModifiers::new(true, false, false, false));
        let now = Instant::now();
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(43),
                KeyState::Pressed,
                ctrl,
                Some(key::KEY_h),
                None,
                false,
                now
            ),
            FilterResult::Intercept(Some(Action::ReloadConfig))
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(43),
                KeyState::Released,
                ctrl,
                Some(key::KEY_h),
                None,
                false,
                now
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(43),
                KeyState::Pressed,
                ctrl,
                None,
                None,
                false,
                now
            ),
            FilterResult::Intercept(Some(Action::ReloadConfig))
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(44),
                KeyState::Pressed,
                ctrl,
                Some(key::KEY_h),
                None,
                false,
                now
            ),
            FilterResult::Intercept(Some(Action::Close))
        ));
    }

    #[test]
    fn keycode_release_tap_uses_the_same_precedence_as_press() {
        let config = sweets_config::load_source(
            Path::new("/test/physical-tap.lua"),
            br#"
                sweets.bind("h", "close")
                sweets.bind("code:43", "reload", { on = "release" })
            "#,
        )
        .expect("release keycode binding should load");
        let mut shortcuts = ShortcutState::new(&config);
        let now = Instant::now();
        for state in [KeyState::Pressed, KeyState::Released] {
            assert!(matches!(
                shortcuts.filter_event(
                    ShortcutEvent {
                        keycode: Keycode::new(43),
                        state,
                        modifiers: Some(BindingModifiers::new(false, false, false, false)),
                        keysym: Some(key::KEY_h),
                        current_keysym: Some(key::KEY_h),
                        virtual_terminal: None,
                        locked: false,
                    },
                    false,
                    now
                ),
                FilterResult::Forward
            ));
        }
        assert!(matches!(
            shortcuts.take_release_action().map(|action| action.action),
            Some(Action::ReloadConfig)
        ));
    }

    #[test]
    fn escape_cancels_an_open_switcher_and_its_release_stays_suppressed() {
        let mut shortcuts = ShortcutState::new(&sweets_config::Config::default());
        let code = Keycode::new(1);
        let now = Instant::now();
        let press =
            shortcuts.intercept_switcher_key(code, KeyState::Pressed, key::KEY_Escape, true);
        assert!(matches!(
            press.map(|action| action.action),
            Some(Action::CancelRecentWindows)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                code,
                KeyState::Released,
                None,
                Some(key::KEY_Escape),
                None,
                false,
                now
            ),
            FilterResult::Intercept(None)
        ));
    }

    #[test]
    fn return_commits_only_while_the_switcher_is_open() {
        let mut shortcuts = ShortcutState::new(&sweets_config::Config::default());
        let code = Keycode::new(28);
        assert!(
            shortcuts
                .intercept_switcher_key(code, KeyState::Pressed, key::KEY_Return, false)
                .is_none()
        );
        let press =
            shortcuts.intercept_switcher_key(code, KeyState::Pressed, key::KEY_Return, true);
        assert!(matches!(
            press.map(|action| action.action),
            Some(Action::CommitRecentWindows)
        ));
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
                current_keysym: keysym,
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
                ..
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
                sweets.bind("F3", "noop")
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

        for state in [KeyState::Pressed, KeyState::Released] {
            assert!(matches!(
                dispatch_at(
                    &mut shortcuts,
                    Keycode::new(69),
                    state,
                    Some(no_modifiers),
                    Some(key::KEY_F3),
                    None,
                    false,
                    true,
                    now,
                ),
                FilterResult::Forward
            ));
        }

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
    fn special_toggle_dispatch_retains_its_launch_command() {
        let config = sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"
                sweets.bind("F10", "special_toggle", "notes", {
                    spawn = { "foot", "--app-id", "sweets-notes" },
                })
            "#,
        )
        .expect("self-launching special toggle should load");
        let mut shortcuts = ShortcutState::new(&config);
        let now = Instant::now();
        let FilterResult::Intercept(Some(action)) = filter_at(
            &mut shortcuts,
            Keycode::new(76),
            KeyState::Pressed,
            Some(BindingModifiers::new(false, false, false, false)),
            Some(key::KEY_F10),
            None,
            false,
            now,
        ) else {
            panic!("special toggle binding should dispatch");
        };
        let Action::ToggleSpecialWorkspace {
            name,
            spawn: Some(command),
        } = action
        else {
            panic!("dispatch should carry the special name and launch command");
        };
        assert_eq!(name.as_str(), "notes");
        assert_eq!(command.argv(), ["foot", "--app-id", "sweets-notes"]);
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
    fn inhibited_shared_prefix_consumes_the_non_exempt_branch_and_balances_releases() {
        let config = sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"
                sweets.bind("MOD+b f", "close", { allow_inhibiting = false })
                sweets.bind("MOD+b c", "close")
            "#,
        )
        .expect("mixed-prefix bindings");
        let mut shortcuts = ShortcutState::new(&config);
        let now = Instant::now();
        let logo = Some(BindingModifiers::new(false, false, false, true));
        let none = Some(BindingModifiers::new(false, false, false, false));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(48),
                KeyState::Pressed,
                logo,
                Some(key::KEY_b),
                None,
                true,
                now
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(48),
                KeyState::Released,
                none,
                Some(key::KEY_b),
                None,
                true,
                now
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(54),
                KeyState::Pressed,
                none,
                Some(key::KEY_c),
                None,
                true,
                now
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(54),
                KeyState::Released,
                none,
                Some(key::KEY_c),
                None,
                true,
                now
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            filter_at(
                &mut shortcuts,
                Keycode::new(41),
                KeyState::Pressed,
                none,
                Some(key::KEY_f),
                None,
                true,
                now
            ),
            FilterResult::Forward
        ));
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
    fn key_pointer_and_scroll_lists_dispatch_their_members_in_order() {
        let config = sweets_config::load_source(
            Path::new("/test/actions.lua"),
            br#"
                sweets.bind("Ctrl+F1", { { "toggle_floating" }, { "center_window" } })
                sweets.bind_mouse("MOD+BTN_MIDDLE", { { "toggle_floating" }, { "center_window" } })
                sweets.bind_scroll("MOD+ScrollDown", { { "toggle_floating" }, { "center_window" } })
                sweets.bind("Ctrl+F2", { { "close" }, { "quit", "now" } }, { on = "release" })
                sweets.hot_corner("top-left", { { "toggle_floating" }, { "center_window" } })
                sweets.gesture({ fingers = 4, direction = "up",
                    action = { { "toggle_floating" }, { "center_window" } } })
            "#,
        )
        .expect("list configuration");
        let mut shortcuts = ShortcutState::new(&config);
        let now = Instant::now();
        let ctrl = Some(BindingModifiers::new(true, false, false, false));
        let press = shortcuts.filter_event(
            ShortcutEvent {
                keycode: Keycode::new(67),
                state: KeyState::Pressed,
                modifiers: ctrl,
                keysym: Some(key::KEY_F1),
                current_keysym: Some(key::KEY_F1),
                virtual_terminal: None,
                locked: false,
            },
            false,
            now,
        );
        let FilterResult::Intercept(Some(dispatched)) = press else {
            panic!("key list did not dispatch");
        };
        assert_eq!(dispatched.action, Action::ToggleFloating);
        assert_eq!(dispatched.remaining(), [Action::CenterWindow]);
        assert_eq!(dispatched.log_name(), "actions");

        let Some(ButtonMatch::Action(dispatched)) = shortcuts.match_button(
            0x112,
            SUPER,
            false,
            sweets_config::BindingContext::All,
            false,
            now,
        ) else {
            panic!("mouse list did not dispatch");
        };
        assert_eq!(dispatched.action, Action::ToggleFloating);
        assert_eq!(dispatched.remaining(), [Action::CenterWindow]);
        assert!(shortcuts.release_suppressed_button(0x112));

        let dispatched = shortcuts
            .match_scroll(
                ScrollDirection::Down,
                SUPER,
                false,
                sweets_config::BindingContext::All,
                now,
            )
            .expect("scroll list");
        assert_eq!(dispatched.action, Action::ToggleFloating);
        assert_eq!(dispatched.remaining(), [Action::CenterWindow]);

        for action in [
            config.hot_corners().declarations()[0].action(),
            match config.gestures().bindings()[0].action() {
                sweets_config::GestureAction::Discrete(action) => action,
                _ => panic!("gesture must be discrete"),
            },
        ] {
            let dispatched = super::dispatched_from_binding(action).expect("discrete list");
            assert_eq!(dispatched.action, Action::ToggleFloating);
            assert_eq!(dispatched.remaining(), [Action::CenterWindow]);
        }

        for state in [KeyState::Pressed, KeyState::Released] {
            let result = shortcuts.filter_event(
                ShortcutEvent {
                    keycode: Keycode::new(68),
                    state,
                    modifiers: ctrl,
                    keysym: Some(key::KEY_F2),
                    current_keysym: Some(key::KEY_F2),
                    virtual_terminal: None,
                    locked: false,
                },
                false,
                now,
            );
            assert!(matches!(result, FilterResult::Forward));
        }
        let release = shortcuts.take_release_action().expect("release list");
        assert_eq!(release.action, Action::Close);
        assert!(matches!(
            release.remaining().last(),
            Some(Action::Quit {
                trigger: Some(_),
                ..
            })
        ));
    }

    #[test]
    fn a_mouse_binding_shares_the_trie_with_the_built_in_grabs() {
        let mut shortcuts = ShortcutState::new(&pointer_config());
        assert_eq!(
            shortcuts.match_button(
                0x110,
                SUPER,
                false,
                sweets_config::BindingContext::All,
                false,
                Instant::now()
            ),
            Some(ButtonMatch::Grab(GrabRequest::Move)),
            "the built-in move grab survives an unrelated mouse declaration"
        );
        assert_eq!(
            shortcuts.match_button(
                0x111,
                SUPER,
                false,
                sweets_config::BindingContext::All,
                false,
                Instant::now()
            ),
            Some(ButtonMatch::Grab(GrabRequest::Resize {
                keep_aspect: false,
                mode: sweets_config::ResizeMode::default(),
            }))
        );
        assert_eq!(
            shortcuts.match_button(
                0x112,
                SUPER,
                false,
                sweets_config::BindingContext::All,
                false,
                Instant::now()
            ),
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
        assert_eq!(
            shortcuts.match_button(
                0x112,
                None,
                false,
                sweets_config::BindingContext::All,
                false,
                Instant::now()
            ),
            None
        );
        assert_eq!(
            shortcuts.match_button(
                0x112,
                Some(BindingModifiers::new(true, false, false, false)),
                false,
                sweets_config::BindingContext::All,
                false,
                Instant::now()
            ),
            None
        );
    }

    /// the locked filter treats a mouse binding exactly as it treats a key one
    #[test]
    fn only_an_authorized_mouse_binding_runs_while_locked() {
        let mut shortcuts = ShortcutState::new(&pointer_config());
        assert_eq!(
            shortcuts.match_button(
                0x112,
                SUPER,
                true,
                sweets_config::BindingContext::All,
                false,
                Instant::now()
            ),
            None
        );
        assert_eq!(
            shortcuts.match_button(
                0x110,
                SUPER,
                true,
                sweets_config::BindingContext::All,
                false,
                Instant::now()
            ),
            None,
            "a grab is never authorized because only a spawn may be"
        );
        let Some(ButtonMatch::Action(dispatched)) = shortcuts.match_button(
            0x113,
            SUPER,
            true,
            sweets_config::BindingContext::All,
            false,
            Instant::now(),
        ) else {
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
            shortcuts.match_scroll(
                ScrollDirection::Down,
                SUPER,
                false,
                sweets_config::BindingContext::All,
                at,
            )
        };
        assert!(fire(&mut shortcuts, start).is_some());
        assert!(
            fire(&mut shortcuts, start + Duration::from_millis(199)).is_none(),
            "a second detent inside the cooldown is dropped"
        );
        assert!(fire(&mut shortcuts, start + Duration::from_millis(200)).is_some());
        assert!(
            shortcuts
                .match_scroll(
                    ScrollDirection::Up,
                    SUPER,
                    false,
                    sweets_config::BindingContext::All,
                    start
                )
                .is_some(),
            "the cooldown belongs to one binding rather than to scrolling"
        );
        assert!(
            shortcuts
                .match_scroll(
                    ScrollDirection::Left,
                    SUPER,
                    false,
                    sweets_config::BindingContext::All,
                    start
                )
                .is_none()
        );
    }

    /// a bound modifier owns every direction, so one gesture cannot both run a
    /// binding and scroll the focused client
    #[test]
    fn a_bound_modifier_consumes_every_scroll_direction() {
        let shortcuts = ShortcutState::new(&pointer_config());
        assert!(shortcuts.scroll_is_bound(SUPER, false, sweets_config::BindingContext::All));
        assert!(
            !shortcuts.scroll_is_bound(SUPER, true, sweets_config::BindingContext::All),
            "no scroll binding here is authorized while locked"
        );
        assert!(!shortcuts.scroll_is_bound(None, false, sweets_config::BindingContext::All));
        assert!(!shortcuts.scroll_is_bound(
            Some(BindingModifiers::new(false, true, false, true)),
            false,
            sweets_config::BindingContext::All
        ));

        let unbound = ShortcutState::new(&chord_config());
        assert!(
            !unbound.scroll_is_bound(SUPER, false, sweets_config::BindingContext::All),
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
            shortcuts.match_button(
                0x112,
                SUPER,
                false,
                sweets_config::BindingContext::All,
                false,
                Instant::now()
            ),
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
mod release_tests {
    use std::{path::Path, time::Instant};

    use smithay::{
        backend::input::{KeyState, Keycode},
        input::keyboard::{FilterResult, keysyms as key},
    };
    use sweets_config::BindingModifiers;

    use super::{Action, LockAuthority, ShortcutEvent, ShortcutState, TapCandidate};

    const MOD: Keycode = Keycode::new(133);
    const LETTER: Keycode = Keycode::new(40);

    fn config() -> sweets_config::Config {
        sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"
                sweets.bind("Super_L", "spawn", { "tap" }, { on = "release" })
                sweets.bind("MOD+d", "spawn", { "chord" })
            "#,
        )
        .expect("release config")
    }

    fn key_event(
        shortcuts: &mut ShortcutState,
        keycode: Keycode,
        state: KeyState,
        keysym: u32,
        logo: bool,
        locked: bool,
    ) -> FilterResult<Option<super::DispatchedAction>> {
        shortcuts.filter_event(
            ShortcutEvent {
                keycode,
                state,
                modifiers: Some(BindingModifiers::new(false, false, false, logo)),
                keysym: Some(keysym),
                current_keysym: Some(keysym),
                virtual_terminal: None,
                locked,
            },
            false,
            Instant::now(),
        )
    }

    #[test]
    fn bare_modifier_tap_forwards_both_edges_and_runs_once() {
        let mut shortcuts = ShortcutState::new(&config());
        assert!(matches!(
            key_event(
                &mut shortcuts,
                MOD,
                KeyState::Pressed,
                key::KEY_Super_L,
                true,
                false
            ),
            FilterResult::Forward
        ));
        assert!(matches!(
            key_event(
                &mut shortcuts,
                MOD,
                KeyState::Released,
                key::KEY_Super_L,
                false,
                false
            ),
            FilterResult::Forward
        ));
        assert!(matches!(
            shortcuts.take_release_action(),
            Some(super::DispatchedAction {
                action: Action::Spawn(_),
                ..
            })
        ));
        assert!(shortcuts.take_release_action().is_none());
    }

    #[test]
    fn intervening_letter_cancels_modifier_tap_but_its_chord_still_runs() {
        let mut shortcuts = ShortcutState::new(&config());
        let _ = key_event(
            &mut shortcuts,
            MOD,
            KeyState::Pressed,
            key::KEY_Super_L,
            true,
            false,
        );
        assert!(matches!(
            key_event(
                &mut shortcuts,
                LETTER,
                KeyState::Pressed,
                key::KEY_d,
                true,
                false
            ),
            FilterResult::Intercept(Some(super::DispatchedAction {
                action: Action::Spawn(_),
                ..
            }))
        ));
        let _ = key_event(
            &mut shortcuts,
            LETTER,
            KeyState::Released,
            key::KEY_d,
            true,
            false,
        );
        let _ = key_event(
            &mut shortcuts,
            MOD,
            KeyState::Released,
            key::KEY_Super_L,
            false,
            false,
        );
        assert!(shortcuts.take_release_action().is_none());
    }

    #[test]
    fn cancelled_candidate_cannot_fire_on_release() {
        let mut shortcuts = ShortcutState::new(&config());
        let _ = key_event(
            &mut shortcuts,
            MOD,
            KeyState::Pressed,
            key::KEY_Super_L,
            true,
            false,
        );
        shortcuts.cancel_tap_candidate();
        let _ = key_event(
            &mut shortcuts,
            MOD,
            KeyState::Released,
            key::KEY_Super_L,
            false,
            false,
        );
        assert!(shortcuts.take_release_action().is_none());
    }

    #[test]
    fn tap_candidate_fold_cancels_every_lost_release_condition() {
        let candidate = TapCandidate {
            keycode: MOD,
            locked: false,
            inhibited: false,
            keysym: None,
            current_keysym: None,
        };
        assert_eq!(
            candidate.cancel_reason(true, false, false, false, true),
            None
        );
        for state in [
            (false, false, false, false, true),
            (true, true, false, false, true),
            (true, false, true, false, true),
            (true, false, false, true, true),
            (true, false, false, false, false),
        ] {
            assert!(
                candidate
                    .cancel_reason(state.0, state.1, state.2, state.3, state.4)
                    .is_some(),
                "a lost-release condition left the tap armed: {state:?}"
            );
        }
    }

    #[test]
    fn authorized_release_spawn_retains_lock_authority() {
        let config = sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"sweets.bind("F1", "spawn", { "allowed" }, { on = "release", allow_when_locked = true })"#,
        )
        .expect("locked release config");
        let mut shortcuts = ShortcutState::new(&config);
        let keycode = Keycode::new(67);
        let _ = key_event(
            &mut shortcuts,
            keycode,
            KeyState::Pressed,
            key::KEY_F1,
            false,
            true,
        );
        let _ = key_event(
            &mut shortcuts,
            keycode,
            KeyState::Released,
            key::KEY_F1,
            false,
            true,
        );
        assert!(matches!(
            shortcuts.take_release_action(),
            Some(super::DispatchedAction {
                lock_authority: LockAuthority::Allow,
                ..
            })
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
                current_keysym: Some(keysym),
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

    fn unmatched_config(policy: &str) -> sweets_config::Config {
        let source = format!(
            r#"
            sweets.mode("resize", function()
                sweets.bind("Escape", "mode", "default")
                sweets.bind("b f", "noop")
                sweets.bind("F1", "noop")
            end, {{ unmatched = "{policy}" }})
        "#
        );
        sweets_config::load_source(Path::new("/test/mode.lua"), source.as_bytes())
            .expect("valid mode policy")
    }

    #[test]
    fn unmatched_root_policy_balances_keys_across_exit_and_reload() {
        let a = Keycode::new(38);
        for policy in ["forward", "consume", "exit"] {
            let mut shortcuts = ShortcutState::new(&unmatched_config(policy));
            assert!(shortcuts.set_mode(resize_mode()));
            let result = press(&mut shortcuts, a, none(), key::KEY_a);
            match policy {
                "forward" => assert!(matches!(result, FilterResult::Forward)),
                "consume" => assert!(matches!(result, FilterResult::Intercept(None))),
                _ => {
                    assert!(
                        matches!(result, FilterResult::Intercept(Some(Action::SetBindingMode(index))) if index.is_default())
                    );
                    assert!(shortcuts.reset_mode());
                }
            }
            if policy == "consume" {
                shortcuts.replace_bindings(&unmatched_config("forward"));
            }
            let release = key_event(
                &mut shortcuts,
                a,
                KeyState::Released,
                none(),
                key::KEY_a,
                false,
            );
            assert_eq!(
                matches!(release, FilterResult::Forward),
                policy == "forward"
            );
        }
    }

    #[test]
    fn unmatched_policy_respects_modifiers_inhibition_lock_and_sequence_ownership() {
        let a = Keycode::new(38);
        for (keysym, inhibited, locked) in [
            (key::KEY_Shift_L, false, false),
            (key::KEY_ISO_Level3_Shift, false, false),
            (key::KEY_a, true, false),
            (key::KEY_a, false, true),
        ] {
            let mut shortcuts = ShortcutState::new(&unmatched_config("exit"));
            assert!(shortcuts.set_mode(resize_mode()));
            let result = shortcuts.filter_key(
                ShortcutEvent {
                    keycode: a,
                    state: KeyState::Pressed,
                    modifiers: none(),
                    keysym: Some(keysym),
                    current_keysym: Some(keysym),
                    virtual_terminal: None,
                    locked,
                },
                inhibited,
                Instant::now(),
            );
            assert!(matches!(result, FilterResult::Forward));
            assert_eq!(shortcuts.mode_name(), Some("resize"));
        }
        let mut shortcuts = ShortcutState::new(&unmatched_config("exit"));
        assert!(shortcuts.set_mode(resize_mode()));
        assert!(matches!(
            press(&mut shortcuts, Keycode::new(67), none(), key::KEY_F1),
            FilterResult::Intercept(Some(Action::Noop))
        ));
        assert!(matches!(
            press(&mut shortcuts, Keycode::new(56), none(), key::KEY_b),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            press(&mut shortcuts, a, none(), key::KEY_a),
            FilterResult::Intercept(None)
        ));
        assert_eq!(shortcuts.mode_name(), Some("resize"));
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
                current_keysym: Some(key::KEY_XF86Switch_VT_3),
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

#[cfg(test)]
mod repeat_tests {
    use std::{
        path::Path,
        time::{Duration, Instant},
    };

    use smithay::{
        backend::input::{KeyState, Keycode},
        input::keyboard::{FilterResult, keysyms as key},
    };
    use sweets_config::{BindingAction, BindingModeIndex, BindingModifiers};

    use super::{
        Action, BindingRepeatCancel, BindingRepeatTimerUpdate, ButtonMatch, RepeatTick,
        ShortcutEvent, ShortcutState,
    };

    const VOLUME: Keycode = Keycode::new(123);
    const MUTE: Keycode = Keycode::new(121);
    const NONE: Option<BindingModifiers> = Some(BindingModifiers::new(false, false, false, false));
    const SUPER: Option<BindingModifiers> = Some(BindingModifiers::new(false, false, false, true));

    fn config() -> sweets_config::Config {
        sweets_config::load_source(
            Path::new("/test/sweets.lua"),
            br#"
                sweets.bind("XF86AudioRaiseVolume", "spawn", { "up" },
                            { repeating = true, cooldown = 100, allow_extra_modifiers = true })
                sweets.bind("XF86AudioMute", "spawn", { "mute" }, { cooldown = 300 })
                sweets.bind_mouse("MOD+BTN_MIDDLE", "close", { cooldown = 300 })
                sweets.bind("MOD+r", "mode", "resize")
                sweets.mode("resize", function()
                    sweets.bind("Escape", "mode", "default")
                end)
            "#,
        )
        .expect("test repeat configuration should load")
    }

    fn key(
        shortcuts: &mut ShortcutState,
        keycode: Keycode,
        state: KeyState,
        keysym: u32,
        now: Instant,
    ) -> FilterResult<Option<Action>> {
        key_with_modifiers(shortcuts, keycode, state, keysym, NONE, now)
    }

    fn key_with_modifiers(
        shortcuts: &mut ShortcutState,
        keycode: Keycode,
        state: KeyState,
        keysym: u32,
        modifiers: Option<BindingModifiers>,
        now: Instant,
    ) -> FilterResult<Option<Action>> {
        let event = ShortcutEvent {
            keycode,
            state,
            modifiers,
            keysym: Some(keysym),
            current_keysym: Some(keysym),
            virtual_terminal: None,
            locked: false,
        };
        match shortcuts.filter_key(event, false, now) {
            FilterResult::Forward => FilterResult::Forward,
            FilterResult::Intercept(dispatched) => {
                FilterResult::Intercept(dispatched.map(|dispatched| dispatched.action))
            }
        }
    }

    fn scheduled(shortcuts: &mut ShortcutState) -> u64 {
        match shortcuts.take_repeat_timer_update() {
            BindingRepeatTimerUpdate::Schedule { revision, .. } => revision,
            _ => panic!("expected a scheduled repeat"),
        }
    }

    fn ticks(shortcuts: &mut ShortcutState, revision: u64, at: Instant) -> Option<bool> {
        match shortcuts.repeat_tick(revision, at) {
            RepeatTick::Stale => None,
            RepeatTick::Continue(_, dispatched) => Some(dispatched.is_some()),
        }
    }

    #[test]
    fn a_held_binding_repeats_inside_its_cooldown_until_released() {
        let mut shortcuts = ShortcutState::new(&config());
        let start = Instant::now();
        let volume = key::KEY_XF86AudioRaiseVolume;
        assert!(matches!(
            key_with_modifiers(
                &mut shortcuts,
                VOLUME,
                KeyState::Pressed,
                volume,
                SUPER,
                start
            ),
            FilterResult::Intercept(Some(Action::Spawn(_)))
        ));
        let revision = scheduled(&mut shortcuts);
        assert_eq!(
            ticks(&mut shortcuts, revision, start + Duration::from_millis(50)),
            Some(false),
            "a tick inside the cooldown keeps the repeat but runs nothing"
        );
        assert_eq!(
            ticks(&mut shortcuts, revision, start + Duration::from_millis(100)),
            Some(true)
        );
        assert!(matches!(
            key_with_modifiers(
                &mut shortcuts,
                VOLUME,
                KeyState::Released,
                volume,
                SUPER,
                start
            ),
            FilterResult::Intercept(None)
        ));
        assert!(matches!(
            shortcuts.take_repeat_timer_update(),
            BindingRepeatTimerUpdate::Cancel
        ));
        assert_eq!(ticks(&mut shortcuts, revision, start), None);
    }

    #[test]
    fn only_an_opted_in_binding_repeats_and_another_press_ends_it() {
        let mut shortcuts = ShortcutState::new(&config());
        let now = Instant::now();
        let _ = key(
            &mut shortcuts,
            MUTE,
            KeyState::Pressed,
            key::KEY_XF86AudioMute,
            now,
        );
        assert!(shortcuts.held_repeat().is_none());

        let volume = key::KEY_XF86AudioRaiseVolume;
        let _ = key(&mut shortcuts, VOLUME, KeyState::Pressed, volume, now);
        assert!(shortcuts.held_repeat().is_some());
        let _ = key(
            &mut shortcuts,
            Keycode::new(38),
            KeyState::Pressed,
            key::KEY_a,
            now,
        );
        assert!(shortcuts.held_repeat().is_none());
    }

    #[test]
    fn a_mode_change_or_rebuild_ends_a_repeat() {
        let config = config();
        let mut shortcuts = ShortcutState::new(&config);
        let volume = key::KEY_XF86AudioRaiseVolume;
        let now = Instant::now();
        let _ = key(&mut shortcuts, VOLUME, KeyState::Pressed, volume, now);
        let resize = config
            .bindings()
            .iter()
            .find_map(|binding| match binding.action() {
                BindingAction::SetMode(index) if *index != BindingModeIndex::DEFAULT => {
                    Some(*index)
                }
                _ => None,
            })
            .expect("the configuration enters one mode");
        assert!(shortcuts.set_mode(resize));
        assert!(shortcuts.held_repeat().is_none());

        assert!(shortcuts.reset_mode());
        let _ = key(&mut shortcuts, VOLUME, KeyState::Pressed, volume, now);
        shortcuts.replace_bindings(&config);
        assert!(shortcuts.held_repeat().is_none());
        assert!(!shortcuts.cancel_repeat(BindingRepeatCancel::Released));
    }

    #[test]
    fn a_cooldown_consumes_a_key_or_button_without_running_it() {
        let mut shortcuts = ShortcutState::new(&config());
        let start = Instant::now();
        let mute = key::KEY_XF86AudioMute;
        let _ = key(&mut shortcuts, MUTE, KeyState::Pressed, mute, start);
        let _ = key(&mut shortcuts, MUTE, KeyState::Released, mute, start);
        let soon = start + Duration::from_millis(299);
        assert!(matches!(
            key(&mut shortcuts, MUTE, KeyState::Pressed, mute, soon),
            FilterResult::Intercept(None)
        ));
        assert!(
            matches!(
                key(&mut shortcuts, MUTE, KeyState::Released, mute, soon),
                FilterResult::Intercept(None)
            ),
            "a refused press still balances its release"
        );

        assert!(matches!(
            shortcuts.match_button(
                0x112,
                SUPER,
                false,
                sweets_config::BindingContext::All,
                false,
                start
            ),
            Some(ButtonMatch::Action(_))
        ));
        assert!(shortcuts.release_suppressed_button(0x112));
        assert_eq!(
            shortcuts.match_button(
                0x112,
                SUPER,
                false,
                sweets_config::BindingContext::All,
                false,
                soon
            ),
            Some(ButtonMatch::CoolingDown)
        );
        assert!(shortcuts.release_suppressed_button(0x112));
        assert!(matches!(
            shortcuts.match_button(
                0x112,
                SUPER,
                false,
                sweets_config::BindingContext::All,
                false,
                start + Duration::from_millis(300)
            ),
            Some(ButtonMatch::Action(_))
        ));
    }
}

#[cfg(test)]
mod extra_modifier_tests {
    use std::{path::Path, time::Instant};

    use smithay::{
        backend::input::{KeyState, Keycode},
        input::keyboard::{FilterResult, keysyms as key},
    };
    use sweets_config::BindingModifiers;

    use super::{Action, ShortcutEvent, ShortcutState};

    fn press(
        source: &str,
        modifiers: BindingModifiers,
        code: u32,
        symbol: u32,
        inhibited: bool,
        locked: bool,
    ) -> FilterResult<Option<Action>> {
        let config =
            sweets_config::load_source(Path::new("/test/extra-modifiers.lua"), source.as_bytes())
                .expect("valid binding configuration");
        let mut shortcuts = ShortcutState::new(&config);
        match shortcuts.filter_event(
            ShortcutEvent {
                keycode: Keycode::new(code),
                state: KeyState::Pressed,
                modifiers: Some(modifiers),
                keysym: Some(symbol),
                current_keysym: Some(symbol),
                virtual_terminal: None,
                locked,
            },
            inhibited,
            Instant::now(),
        ) {
            FilterResult::Forward => FilterResult::Forward,
            FilterResult::Intercept(action) => {
                FilterResult::Intercept(action.map(|action| action.action))
            }
        }
    }

    #[test]
    fn media_binding_accepts_each_extra_modifier() {
        let source = r#"sweets.bind("XF86AudioMute", "close", { allow_extra_modifiers = true })"#;
        for held in [
            BindingModifiers::new(false, true, false, false),
            BindingModifiers::new(true, false, false, false),
            BindingModifiers::new(false, false, true, false),
            BindingModifiers::new(false, false, false, true),
            BindingModifiers::with_levels(false, false, false, false, true, false),
        ] {
            assert!(
                matches!(
                    press(source, held, 121, key::KEY_XF86AudioMute, false, false),
                    FilterResult::Intercept(Some(Action::Close))
                ),
                "modifier {held:?}"
            );
        }
    }

    #[test]
    fn exact_symbol_wins_over_permissive_physical_key() {
        let source = r#"
            sweets.bind("code:121", "close", { allow_extra_modifiers = true })
            sweets.bind("Shift+XF86AudioMute", "reload")
        "#;
        assert!(matches!(
            press(
                source,
                BindingModifiers::new(false, true, false, false),
                121,
                key::KEY_XF86AudioMute,
                false,
                false
            ),
            FilterResult::Intercept(Some(Action::ReloadConfig))
        ));
    }

    #[test]
    fn physical_fallback_survives_keysym_translation() {
        let source = r#"sweets.bind("code:121", "close", { allow_extra_modifiers = true })"#;
        assert!(matches!(
            press(
                source,
                BindingModifiers::new(false, true, false, false),
                121,
                key::KEY_F8,
                false,
                false
            ),
            FilterResult::Intercept(Some(Action::Close))
        ));
    }

    #[test]
    fn permissive_match_keeps_inhibition_and_lock_gates() {
        let source = r#"sweets.bind("XF86AudioMute", "close", { allow_extra_modifiers = true })"#;
        let shift = BindingModifiers::new(false, true, false, false);
        for (inhibited, locked) in [(true, false), (false, true)] {
            assert!(matches!(
                press(
                    source,
                    shift,
                    121,
                    key::KEY_XF86AudioMute,
                    inhibited,
                    locked
                ),
                FilterResult::Forward
            ));
        }
    }
}
