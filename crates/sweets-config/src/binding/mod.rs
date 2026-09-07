pub(crate) mod emergency;
mod key;
pub(crate) mod lua;
mod modifier;
mod pointer;
mod trigger;

use std::{collections::HashSet, sync::Arc, time::Duration};

use crate::LayoutKind;

pub use self::trigger::{
    BindingButton, BindingKey, BindingModifiers, BindingScroll, BindingTrigger, ScrollDirection,
};

use self::{
    emergency::emergency_bindings,
    key::{KeyTemplate, parse_sequence},
    pointer::{PointerTemplate, TriggerKind, classify, parse_button, parse_scroll},
};

pub(crate) const CTRL: u8 = 1;
pub(crate) const SHIFT: u8 = 1 << 1;
pub(crate) const ALT: u8 = 1 << 2;
pub(crate) const SUPER: u8 = 1 << 3;
const BINDING_LIMIT: usize = 256;

/// Modifier selected by `MOD` in a key specification
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModKey {
    Super,
    Alt,
}

impl ModKey {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("super") {
            Some(Self::Super)
        } else if name.eq_ignore_ascii_case("alt") {
            Some(Self::Alt)
        } else {
            None
        }
    }

    pub(crate) const fn bit(self) -> u8 {
        match self {
            Self::Super => SUPER,
            Self::Alt => ALT,
        }
    }
}

/// Direction accepted by spatial binding actions
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// Forward or reverse cycle direction
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CycleDirection {
    Next,
    Previous,
}

/// Physical axis affected by a keyboard resize action
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResizeAxis {
    Horizontal,
    Vertical,
}

/// Focused-window resize direction
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResizeDirection {
    Grow,
    Shrink,
}

/// Workspace set affected by a layout reset action
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayoutResetScope {
    Current,
    All,
}

/// Validated direct process argv. No shell interpretation is performed
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectCommand {
    argv: Arc<[String]>,
}

impl DirectCommand {
    pub(crate) fn new(argv: Vec<String>) -> Self {
        Self { argv: argv.into() }
    }

    /// Complete argv, including the executable at index zero
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    /// Executable passed directly to `Command::new`
    pub fn program(&self) -> &str {
        // The private constructor is used only after the parser has validated
        // a non-empty argv or by the non-empty emergency terminal binding.
        &self.argv[0]
    }

    /// Arguments following the executable
    pub fn arguments(&self) -> &[String] {
        // The same non-empty argv invariant makes this boundary valid.
        &self.argv[1..]
    }
}

/// Fully typed action stored in a binding
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BindingAction {
    Spawn(DirectCommand),
    Close,
    Quit,
    ReloadConfig,
    DismissError,
    ToggleShortcutsInhibit,
    ToggleFloating,
    TogglePin,
    ToggleSpecialWorkspace,
    MoveToSpecialWorkspace,
    SwitchToPreviousWorkspace,
    ToggleFullscreen,
    ToggleMaximize,
    Minimize,
    RestoreMinimized,
    FocusCycle(CycleDirection),
    FocusLast,
    FocusUrgent,
    SwapWithMaster,
    CenterWindow,
    CycleLayout(CycleDirection),
    ResetLayout(LayoutResetScope),
    CycleMasterPosition(CycleDirection),
    SetLayout(LayoutKind),
    FocusDirection(Direction),
    FocusOutput(Direction),
    MoveDirection(Direction),
    MoveToOutput(Direction),
    SwitchWorkspace(u8),
    MoveToWorkspace(u8),
    ResizeFocused {
        axis: ResizeAxis,
        direction: ResizeDirection,
    },
    MoveFloating(Direction),
    ResizeFloating {
        axis: ResizeAxis,
        direction: ResizeDirection,
    },
    /// Interactive pointer move of the window under the pointer
    MoveWindow,
    /// Interactive pointer resize of the window under the pointer
    ResizeWindow,
}

impl BindingAction {
    /// Whether this action holds a pointer button for the length of a grab
    const fn requires_button(&self) -> bool {
        matches!(self, Self::MoveWindow | Self::ResizeWindow)
    }
}

/// Rate limit applied to one scroll binding
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ScrollCooldown(u16);

impl ScrollCooldown {
    /// Largest cooldown a configuration may name, in milliseconds
    pub const MAX_MILLIS: i32 = 5_000;

    pub(crate) const fn from_millis(millis: u16) -> Self {
        Self(millis)
    }

    /// Minimum interval between two runs of the binding holding this cooldown
    pub const fn interval(self) -> Duration {
        Duration::from_millis(self.0 as u64)
    }
}

/// One canonical trigger sequence and its typed action
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Binding {
    sequence: Arc<[BindingTrigger]>,
    action: BindingAction,
    allow_when_locked: bool,
    cooldown: ScrollCooldown,
}

impl Binding {
    pub(crate) fn new(trigger: BindingTrigger, action: BindingAction) -> Self {
        Self {
            sequence: Arc::from([trigger]),
            action,
            allow_when_locked: false,
            cooldown: ScrollCooldown::default(),
        }
    }

    fn from_sequence(sequence: Vec<BindingTrigger>, bind: BindOptions) -> Self {
        debug_assert!(!sequence.is_empty());
        Self {
            sequence: sequence.into(),
            action: bind.action,
            allow_when_locked: bind.allow_when_locked,
            cooldown: bind.cooldown,
        }
    }

    /// Complete canonical sequence, containing one to eight trigger steps
    pub fn sequence(&self) -> &[BindingTrigger] {
        &self.sequence
    }

    /// Typed action dispatched for this binding
    pub fn action(&self) -> &BindingAction {
        &self.action
    }

    /// Whether this binding may run while the session is locked
    pub fn allows_when_locked(&self) -> bool {
        self.allow_when_locked
    }

    /// Rate limit between two runs, meaningful only for a scroll binding
    pub fn cooldown(&self) -> ScrollCooldown {
        self.cooldown
    }
}

/// Everything a `bind` declaration carries besides its specification
pub(crate) struct BindOptions {
    pub(crate) action: BindingAction,
    pub(crate) allow_when_locked: bool,
    pub(crate) cooldown: ScrollCooldown,
}

enum PendingKind {
    Bind(BindOptions),
    Unbind,
}

/// One declared trigger, before `MOD` is resolved
enum PendingTrigger {
    Keys(Vec<KeyTemplate>),
    Pointer(PointerTemplate),
}

impl PendingTrigger {
    fn resolve(self, mod_key: ModKey) -> Result<Vec<BindingTrigger>, String> {
        match self {
            Self::Keys(keys) => keys
                .into_iter()
                .map(|key| key.resolve(mod_key))
                .collect::<Result<Vec<_>, _>>(),
            Self::Pointer(pointer) => Ok(vec![pointer.resolve(mod_key)?]),
        }
    }
}

struct PendingBinding {
    spec: String,
    trigger: PendingTrigger,
    kind: PendingKind,
    layer: usize,
}

#[derive(Default)]
pub(crate) struct BindingBuilder {
    pending: Vec<PendingBinding>,
    layer: usize,
}

impl BindingBuilder {
    pub(crate) fn bind(&mut self, spec: String, bind: BindOptions) -> Result<(), String> {
        let trigger = parse_key_spec(&spec)?;
        self.push(spec, trigger, PendingKind::Bind(bind))
    }

    pub(crate) fn bind_button(&mut self, spec: String, bind: BindOptions) -> Result<(), String> {
        let trigger = PendingTrigger::Pointer(parse_button(&spec)?);
        self.push(spec, trigger, PendingKind::Bind(bind))
    }

    pub(crate) fn bind_scroll(&mut self, spec: String, bind: BindOptions) -> Result<(), String> {
        let trigger = PendingTrigger::Pointer(parse_scroll(&spec)?);
        self.push(spec, trigger, PendingKind::Bind(bind))
    }

    /// Removes an active binding of any trigger kind, decided by the
    /// specification's own final component
    pub(crate) fn unbind(&mut self, spec: String) -> Result<(), String> {
        let trigger = match classify(&spec) {
            TriggerKind::Key => parse_key_spec(&spec)?,
            TriggerKind::Button => PendingTrigger::Pointer(parse_button(&spec)?),
            TriggerKind::Scroll => PendingTrigger::Pointer(parse_scroll(&spec)?),
        };
        self.push(spec, trigger, PendingKind::Unbind)
    }

    fn push(
        &mut self,
        spec: String,
        trigger: PendingTrigger,
        kind: PendingKind,
    ) -> Result<(), String> {
        if self.pending.len() == BINDING_LIMIT {
            return Err(format!("binding count exceeds {BINDING_LIMIT}"));
        }
        self.pending.push(PendingBinding {
            spec,
            trigger,
            kind,
            layer: self.layer,
        });
        Ok(())
    }

    pub(crate) fn begin_layer(&mut self) {
        self.layer = self.layer.saturating_add(1);
    }

    pub(crate) fn finish(self, mod_key: ModKey) -> Result<Vec<Binding>, (usize, String)> {
        let mut bindings = emergency_bindings(mod_key);
        let mut mentioned = HashSet::new();
        let mut layer = 0;
        for (index, pending) in self.pending.into_iter().enumerate() {
            if pending.layer != layer {
                mentioned.clear();
                layer = pending.layer;
            }
            let declaration = format!("binding declaration {} `{}`", index + 1, pending.spec);
            let sequence = pending
                .trigger
                .resolve(mod_key)
                .map_err(|error| (pending.layer, format!("{declaration}: {error}")))?;
            if !mentioned.insert(sequence.clone()) {
                return Err((pending.layer, format!("{declaration} is a duplicate")));
            }

            if let PendingKind::Bind(bind) = &pending.kind {
                validate(&declaration, bind, &sequence).map_err(|error| (pending.layer, error))?;
            }

            let existing = bindings
                .iter()
                .position(|binding| binding.sequence() == sequence);
            match (pending.kind, existing) {
                (PendingKind::Bind(bind), Some(existing)) => {
                    bindings[existing] = Binding::from_sequence(sequence, bind);
                }
                (PendingKind::Bind(bind), None) if bindings.len() < BINDING_LIMIT => {
                    if bindings
                        .iter()
                        .any(|binding| sequences_are_ambiguous(binding.sequence(), &sequence))
                    {
                        return Err((
                            pending.layer,
                            format!("{declaration} is an ambiguous key-sequence prefix"),
                        ));
                    }
                    bindings.push(Binding::from_sequence(sequence, bind));
                }
                (PendingKind::Bind(_), None) => {
                    return Err((
                        pending.layer,
                        format!("binding count exceeds {BINDING_LIMIT}"),
                    ));
                }
                (PendingKind::Unbind, Some(existing)) => {
                    // `existing` has the same position-derived invariant
                    bindings.swap_remove(existing);
                }
                (PendingKind::Unbind, None) => {
                    return Err((
                        pending.layer,
                        format!("cannot unbind inactive trigger `{}`", pending.spec),
                    ));
                }
            }
        }
        Ok(bindings)
    }
}

/// Parses a keyboard specification, refusing one that names a pointer trigger
/// so a misplaced `bind` reports the entry point it should have used
fn parse_key_spec(spec: &str) -> Result<PendingTrigger, String> {
    match classify(spec) {
        TriggerKind::Key => Ok(PendingTrigger::Keys(parse_sequence(spec)?)),
        TriggerKind::Button => Err("a mouse button is bound with sweets.bind_mouse".to_owned()),
        TriggerKind::Scroll => {
            Err("a scroll direction is bound with sweets.bind_scroll".to_owned())
        }
    }
}

/// Rules that only hold once a declaration's action and trigger are both known
fn validate(
    declaration: &str,
    bind: &BindOptions,
    sequence: &[BindingTrigger],
) -> Result<(), String> {
    if bind.action.requires_button() && !matches!(sequence, [BindingTrigger::Button(_)]) {
        return Err(format!(
            "{declaration} may not use an interactive pointer action              because it ends when the mouse button holding it is released"
        ));
    }
    if bind.allow_when_locked {
        if !matches!(bind.action, BindingAction::Spawn(_)) {
            return Err(format!(
                "{declaration} may not set allow_when_locked                  because only a spawn binding may run while the session is locked"
            ));
        }
        if sequence.len() != 1 {
            return Err(format!(
                "{declaration} may not set allow_when_locked                  because a key sequence cannot run while the session is locked"
            ));
        }
    }
    if bind.cooldown != ScrollCooldown::default()
        && !matches!(sequence, [BindingTrigger::Scroll(_)])
    {
        return Err(format!(
            "{declaration} may not set a cooldown because only a scroll binding is rate limited"
        ));
    }
    Ok(())
}

fn sequences_are_ambiguous(left: &[BindingTrigger], right: &[BindingTrigger]) -> bool {
    left.len() < right.len() && right.starts_with(left)
        || right.len() < left.len() && left.starts_with(right)
}
