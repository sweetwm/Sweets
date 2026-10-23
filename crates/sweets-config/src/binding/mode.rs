use std::sync::Arc;

use super::Binding;

/// largest number of named binding modes one configuration may declare
pub const BINDING_MODE_LIMIT: usize = 16;

/// the name the default binding set answers to, which no mode may take
pub const DEFAULT_BINDING_MODE: &str = "default";

const NAME_BYTES: usize = 32;

/// what a named mode does with an unbound non-modifier key press
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BindingModeUnmatched {
    /// send the key to the client and keep the mode active
    #[default]
    Forward,
    /// consume the key and keep the mode active
    Consume,
    /// consume the key and return to the default binding set
    Exit,
}

/// validated name of one declared binding mode
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BindingModeName(Arc<str>);

impl BindingModeName {
    /// accepts a short ASCII identifier so the name is safe to display in the
    /// mode indicator and to type into `sweets msg`
    pub(crate) fn parse(name: &str) -> Result<Self, String> {
        if name.is_empty() {
            return Err("a binding mode name must not be empty".to_owned());
        }
        if name.len() > NAME_BYTES {
            return Err(format!(
                "binding mode name `{name}` exceeds {NAME_BYTES} bytes"
            ));
        }
        if name.eq_ignore_ascii_case(DEFAULT_BINDING_MODE) {
            return Err(format!(
                "`{DEFAULT_BINDING_MODE}` names the built-in binding set and may not be redeclared"
            ));
        }
        let mut characters = name.chars();
        let valid = characters
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && characters.all(|character| {
                character.is_ascii_alphanumeric() || character == '_' || character == '-'
            });
        if !valid {
            return Err(format!(
                "binding mode name `{name}` must start with a letter and hold only \
                 ASCII letters, digits, `_`, or `-`"
            ));
        }
        Ok(Self(Arc::from(name)))
    }

    /// name exactly as the configuration spelled it
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// which binding set is active. Zero is always the default set, which is
/// present whether or not the configuration declares a mode
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BindingModeIndex(u16);

impl BindingModeIndex {
    /// the set every reload, session lock and forced reset returns to
    pub const DEFAULT: Self = Self(0);

    /// selects the mode at `position` in [`crate::Config::binding_modes`]
    pub(crate) fn from_position(position: usize) -> Self {
        debug_assert!(position < BINDING_MODE_LIMIT);
        // the declaration limit keeps every accepted position in range and
        // saturating conversion keeps a violated bound selecting the last mode
        // rather than wrapping onto an unrelated one
        Self(u16::try_from(position.saturating_add(1)).unwrap_or(u16::MAX))
    }

    pub const fn is_default(self) -> bool {
        self.0 == 0
    }

    pub const fn named_position(self) -> Option<usize> {
        match self.0 {
            0 => None,
            index => Some(index as usize - 1),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BindingModeSet {
    name: BindingModeName,
    bindings: Arc<[Binding]>,
    unmatched: BindingModeUnmatched,
}

impl BindingModeSet {
    pub(crate) fn new(
        name: BindingModeName,
        bindings: Vec<Binding>,
        unmatched: BindingModeUnmatched,
    ) -> Self {
        Self {
            name,
            bindings: bindings.into(),
            unmatched,
        }
    }

    pub fn name(&self) -> &BindingModeName {
        &self.name
    }

    /// policy for unbound non-modifier key presses at the sequence root
    pub fn unmatched(&self) -> BindingModeUnmatched {
        self.unmatched
    }

    /// complete set matched while this mode is active, including emergency
    /// bindings every mode inherits
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }
}

#[cfg(test)]
mod tests {
    use super::{BINDING_MODE_LIMIT, BindingModeIndex, BindingModeName};

    #[test]
    fn mode_names_reject_the_reserved_default_and_unsafe_spellings() {
        assert!(BindingModeName::parse("resize").is_ok());
        assert!(BindingModeName::parse("move-window_2").is_ok());
        for rejected in [
            "",
            "default",
            "DEFAULT",
            "2fast",
            "-lead",
            "with space",
            "é",
        ] {
            assert!(
                BindingModeName::parse(rejected).is_err(),
                "`{rejected}` should be rejected"
            );
        }
        assert!(BindingModeName::parse(&"a".repeat(33)).is_err());
    }

    #[test]
    fn mode_indices_round_trip_their_declaration_position() {
        assert!(BindingModeIndex::DEFAULT.is_default());
        assert_eq!(BindingModeIndex::DEFAULT.named_position(), None);
        for position in 0..BINDING_MODE_LIMIT {
            let index = BindingModeIndex::from_position(position);
            assert!(!index.is_default());
            assert_eq!(index.named_position(), Some(position));
        }
    }
}
