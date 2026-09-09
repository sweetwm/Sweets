use crate::binding::{ALT, CTRL, SHIFT, SUPER};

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

    /// Whether no relevant modifier is held
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

/// Canonical typed combination used for keyboard binding lookup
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

/// Canonical typed combination used for pointer-button binding lookup
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BindingButton {
    modifiers: BindingModifiers,
    button: u32,
}

impl BindingButton {
    /// Builds a lookup key from active modifiers and an evdev button code
    pub const fn new(modifiers: BindingModifiers, button: u32) -> Self {
        Self { modifiers, button }
    }
}

/// Discrete scroll direction a binding may be attached to
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

/// Canonical typed combination used for scroll binding lookup
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BindingScroll {
    modifiers: BindingModifiers,
    direction: ScrollDirection,
}

impl BindingScroll {
    /// Builds a lookup key from active modifiers and a discrete scroll direction
    pub const fn new(modifiers: BindingModifiers, direction: ScrollDirection) -> Self {
        Self {
            modifiers,
            direction,
        }
    }

    /// Modifiers this scroll binding is held under
    pub const fn modifiers(self) -> BindingModifiers {
        self.modifiers
    }
}

/// One canonical input event a binding step is matched against
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BindingTrigger {
    Key(BindingKey),
    Button(BindingButton),
    Scroll(BindingScroll),
}
