use std::{collections::HashSet, sync::Arc};

use crate::{
    LayoutKind,
    binding_emergency::emergency_bindings,
    binding_key::{KeyTemplate, parse_key},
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

/// Master split resize direction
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
    ToggleShortcutsInhibit,
    ToggleFloating,
    ToggleFullscreen,
    ToggleMaximize,
    Minimize,
    RestoreMinimized,
    FocusCycle(CycleDirection),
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
    ResizeMaster(ResizeDirection),
}

/// One canonical key and its typed action
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyBinding {
    key: BindingKey,
    action: BindingAction,
}

impl KeyBinding {
    pub(crate) const fn new(key: BindingKey, action: BindingAction) -> Self {
        Self { key, action }
    }

    /// Canonical modifier/keysym lookup key
    pub fn key(&self) -> BindingKey {
        self.key
    }

    /// Typed action dispatched for this key
    pub fn action(&self) -> &BindingAction {
        &self.action
    }
}

enum PendingKind {
    Bind(BindingAction),
    Unbind,
}

struct PendingBinding {
    spec: String,
    key: KeyTemplate,
    kind: PendingKind,
    layer: usize,
}

#[derive(Default)]
pub(crate) struct BindingBuilder {
    pending: Vec<PendingBinding>,
    layer: usize,
}

impl BindingBuilder {
    pub(crate) fn bind(&mut self, spec: String, action: BindingAction) -> Result<(), String> {
        self.push(spec, PendingKind::Bind(action))
    }

    pub(crate) fn unbind(&mut self, spec: String) -> Result<(), String> {
        self.push(spec, PendingKind::Unbind)
    }

    fn push(&mut self, spec: String, kind: PendingKind) -> Result<(), String> {
        if self.pending.len() == BINDING_LIMIT {
            return Err(format!("binding count exceeds {BINDING_LIMIT}"));
        }
        let key = parse_key(&spec)?;
        self.pending.push(PendingBinding {
            spec,
            key,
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
            let key = pending.key.resolve(mod_key).map_err(|error| {
                (
                    pending.layer,
                    format!(
                        "binding declaration {} `{}`: {error}",
                        index + 1,
                        pending.spec
                    ),
                )
            })?;
            if !mentioned.insert(key) {
                return Err((
                    pending.layer,
                    format!(
                        "binding declaration {} duplicates `{}`",
                        index + 1,
                        pending.spec
                    ),
                ));
            }

            let existing = bindings.iter().position(|binding| binding.key == key);
            match (pending.kind, existing) {
                (PendingKind::Bind(action), Some(existing)) => {
                    // `existing` came from this vector and no mutation occurs
                    // between the position lookup and replacement.
                    bindings[existing].action = action;
                }
                (PendingKind::Bind(action), None) if bindings.len() < BINDING_LIMIT => {
                    bindings.push(KeyBinding { key, action });
                }
                (PendingKind::Bind(_), None) => {
                    return Err((
                        pending.layer,
                        format!("binding count exceeds {BINDING_LIMIT}"),
                    ));
                }
                (PendingKind::Unbind, Some(existing)) => {
                    // `existing` has the same position-derived invariant.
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
