pub(crate) mod emergency;
mod key;
pub(crate) mod lua;

use std::{collections::HashSet, sync::Arc};

use crate::LayoutKind;

use self::{
    emergency::emergency_bindings,
    key::{KeyTemplate, parse_sequence},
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

/// Active shortcut modifiers relevant to Sweets bindings
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BindingModifiers(u8);

impl BindingModifiers {
    /// Builds the modifier value used by the compositor hot path
    pub const fn new(ctrl: bool, shift: bool, alt: bool, super_key: bool) -> Self {
        Self(
            ((ctrl as u8) * CTRL)
                | ((shift as u8) * SHIFT)
                | ((alt as u8) * ALT)
                | ((super_key as u8) * SUPER),
        )
    }

    pub(crate) const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }
}

/// Canonical typed combination used for binding lookup
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BindingKey {
    modifiers: BindingModifiers,
    keysym: u32,
}

impl BindingKey {
    /// Builds a lookup key from active modifiers and a raw XKB keysym
    pub const fn new(modifiers: BindingModifiers, keysym: u32) -> Self {
        Self { modifiers, keysym }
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

/// Fully typed action stored in a key binding
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BindingAction {
    Spawn(DirectCommand),
    Close,
    Quit,
    ReloadConfig,
    DismissError,
    ToggleShortcutsInhibit,
    ToggleFloating,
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
}

/// One canonical key sequence and its typed action
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyBinding {
    sequence: Arc<[BindingKey]>,
    action: BindingAction,
    allow_when_locked: bool,
}

impl KeyBinding {
    pub(crate) fn new(key: BindingKey, action: BindingAction) -> Self {
        Self {
            sequence: Arc::from([key]),
            action,
            allow_when_locked: false,
        }
    }

    fn from_sequence(
        sequence: Vec<BindingKey>,
        action: BindingAction,
        allow_when_locked: bool,
    ) -> Self {
        debug_assert!(!sequence.is_empty());
        Self {
            sequence: sequence.into(),
            action,
            allow_when_locked,
        }
    }

    /// First canonical modifier/keysym lookup key
    pub fn key(&self) -> BindingKey {
        // Construction and parsing both enforce a non-empty sequence.
        self.sequence[0]
    }

    /// Complete canonical sequence, containing one to eight key combinations
    pub fn sequence(&self) -> &[BindingKey] {
        &self.sequence
    }

    /// Typed action dispatched for this key
    pub fn action(&self) -> &BindingAction {
        &self.action
    }

    /// Whether this binding may run while the session is locked
    pub fn allows_when_locked(&self) -> bool {
        self.allow_when_locked
    }
}

enum PendingKind {
    Bind {
        action: BindingAction,
        allow_when_locked: bool,
    },
    Unbind,
}

struct PendingBinding {
    spec: String,
    sequence: Vec<KeyTemplate>,
    kind: PendingKind,
    layer: usize,
}

#[derive(Default)]
pub(crate) struct BindingBuilder {
    pending: Vec<PendingBinding>,
    layer: usize,
}

impl BindingBuilder {
    pub(crate) fn bind(
        &mut self,
        spec: String,
        action: BindingAction,
        allow_when_locked: bool,
    ) -> Result<(), String> {
        self.push(
            spec,
            PendingKind::Bind {
                action,
                allow_when_locked,
            },
        )
    }

    pub(crate) fn unbind(&mut self, spec: String) -> Result<(), String> {
        self.push(spec, PendingKind::Unbind)
    }

    fn push(&mut self, spec: String, kind: PendingKind) -> Result<(), String> {
        if self.pending.len() == BINDING_LIMIT {
            return Err(format!("binding count exceeds {BINDING_LIMIT}"));
        }
        let sequence = parse_sequence(&spec)?;
        self.pending.push(PendingBinding {
            spec,
            sequence,
            kind,
            layer: self.layer,
        });
        Ok(())
    }

    pub(crate) fn begin_layer(&mut self) {
        self.layer = self.layer.saturating_add(1);
    }

    pub(crate) fn finish(self, mod_key: ModKey) -> Result<Vec<KeyBinding>, (usize, String)> {
        let mut bindings = emergency_bindings(mod_key);
        let mut mentioned = HashSet::new();
        let mut layer = 0;
        for (index, pending) in self.pending.into_iter().enumerate() {
            if pending.layer != layer {
                mentioned.clear();
                layer = pending.layer;
            }
            let sequence = pending
                .sequence
                .into_iter()
                .map(|key| key.resolve(mod_key))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| {
                    (
                        pending.layer,
                        format!(
                            "binding declaration {} `{}`: {error}",
                            index + 1,
                            pending.spec
                        ),
                    )
                })?;
            if !mentioned.insert(sequence.clone()) {
                return Err((
                    pending.layer,
                    format!(
                        "binding declaration {} duplicates `{}`",
                        index + 1,
                        pending.spec
                    ),
                ));
            }

            if let PendingKind::Bind {
                action,
                allow_when_locked: true,
            } = &pending.kind
            {
                if !matches!(action, BindingAction::Spawn(_)) {
                    return Err((
                        pending.layer,
                        format!(
                            "binding declaration {} `{}` may not set allow_when_locked \
                             because only a spawn binding may run while the session is locked",
                            index + 1,
                            pending.spec
                        ),
                    ));
                }
                if sequence.len() != 1 {
                    return Err((
                        pending.layer,
                        format!(
                            "binding declaration {} `{}` may not set allow_when_locked \
                             because a key sequence cannot run while the session is locked",
                            index + 1,
                            pending.spec
                        ),
                    ));
                }
            }

            let existing = bindings
                .iter()
                .position(|binding| binding.sequence() == sequence);
            match (pending.kind, existing) {
                (
                    PendingKind::Bind {
                        action,
                        allow_when_locked,
                    },
                    Some(existing),
                ) => {
                    bindings[existing].action = action;
                    bindings[existing].allow_when_locked = allow_when_locked;
                }
                (
                    PendingKind::Bind {
                        action,
                        allow_when_locked,
                    },
                    None,
                ) if bindings.len() < BINDING_LIMIT => {
                    if bindings
                        .iter()
                        .any(|binding| sequences_are_ambiguous(binding.sequence(), &sequence))
                    {
                        return Err((
                            pending.layer,
                            format!(
                                "binding declaration {} `{}` is an ambiguous key-sequence prefix",
                                index + 1,
                                pending.spec
                            ),
                        ));
                    }
                    bindings.push(KeyBinding::from_sequence(
                        sequence,
                        action,
                        allow_when_locked,
                    ));
                }
                (PendingKind::Bind { .. }, None) => {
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
                        format!("cannot unbind inactive key `{}`", pending.spec),
                    ));
                }
            }
        }
        Ok(bindings)
    }
}

fn sequences_are_ambiguous(left: &[BindingKey], right: &[BindingKey]) -> bool {
    left.len() < right.len() && right.starts_with(left)
        || right.len() < left.len() && left.starts_with(right)
}
