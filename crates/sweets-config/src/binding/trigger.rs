use crate::binding::{ALT, CTRL, SHIFT, SUPER};

/// active shortcut modifiers relevant to Sweets bindings
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BindingModifiers(u8);

impl BindingModifiers {
    /// builds the modifier value used by the compositor hot path
    pub const fn new(ctrl: bool, shift: bool, alt: bool, super_key: bool) -> Self {
        Self::with_levels(ctrl, shift, alt, super_key, false, false)
    }

    /// includes XKB level modifiers in physical shortcut matching
    pub const fn with_levels(
        ctrl: bool,
        shift: bool,
        alt: bool,
        super_key: bool,
        level3: bool,
        level5: bool,
    ) -> Self {
        Self(
            ((ctrl as u8) * CTRL)
                | ((shift as u8) * SHIFT)
                | ((alt as u8) * ALT)
                | ((super_key as u8) * SUPER)
                | ((level3 as u8) * super::ISO_LEVEL3_SHIFT)
                | ((level5 as u8) * super::ISO_LEVEL5_SHIFT),
        )
    }

    pub(crate) const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// whether no relevant modifier is held
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn contains(self, required: Self) -> bool {
        self.0 & required.0 == required.0
    }
    pub(crate) const fn bits(self) -> u8 {
        self.0
    }
}

/// the keymap group used to resolve a keysym binding
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum BindingLayout {
    #[default]
    LatinFallback,
    Current,
}

/// canonical typed combination used for keyboard binding lookup
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BindingKey {
    modifiers: BindingModifiers,
    keysym: u32,
    layout: BindingLayout,
}

impl BindingKey {
    /// builds a lookup key from active modifiers and a raw XKB keysym
    pub const fn new(modifiers: BindingModifiers, keysym: u32) -> Self {
        Self::with_layout(modifiers, keysym, BindingLayout::LatinFallback)
    }
    pub const fn with_layout(
        modifiers: BindingModifiers,
        keysym: u32,
        layout: BindingLayout,
    ) -> Self {
        Self {
            modifiers,
            keysym,
            layout,
        }
    }
    pub const fn layout(self) -> BindingLayout {
        self.layout
    }
    pub const fn keysym(self) -> u32 {
        self.keysym
    }
    pub const fn modifiers(self) -> BindingModifiers {
        self.modifiers
    }
    pub(crate) const fn parts(self) -> (BindingModifiers, u32) {
        (self.modifiers, self.keysym)
    }
}

/// canonical typed combination for an XKB keycode and held modifiers
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BindingKeyCode {
    modifiers: BindingModifiers,
    code: u32,
}

impl BindingKeyCode {
    pub const fn new(modifiers: BindingModifiers, code: u32) -> Self {
        Self { modifiers, code }
    }

    pub const fn code(self) -> u32 {
        self.code
    }

    pub const fn modifiers(self) -> BindingModifiers {
        self.modifiers
    }

    pub(crate) const fn parts(self) -> (BindingModifiers, u32) {
        (self.modifiers, self.code)
    }
}

/// canonical typed combination used for pointer button binding lookup
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BindingButton {
    modifiers: BindingModifiers,
    button: u32,
}

impl BindingButton {
    /// builds a lookup key from active modifiers and an evdev button code
    pub const fn new(modifiers: BindingModifiers, button: u32) -> Self {
        Self { modifiers, button }
    }
    pub(crate) const fn parts(self) -> (BindingModifiers, u32) {
        (self.modifiers, self.button)
    }
}

/// discrete scroll direction a binding may be attached to
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BindingScroll {
    modifiers: BindingModifiers,
    direction: ScrollDirection,
}

impl BindingScroll {
    pub const fn new(modifiers: BindingModifiers, direction: ScrollDirection) -> Self {
        Self {
            modifiers,
            direction,
        }
    }

    pub const fn modifiers(self) -> BindingModifiers {
        self.modifiers
    }
    pub(crate) const fn direction(self) -> ScrollDirection {
        self.direction
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BindingTrigger {
    Key(BindingKey),
    KeyCode(BindingKeyCode),
    Button(BindingButton),
    Scroll(BindingScroll),
}
