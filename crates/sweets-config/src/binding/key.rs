use xkbcommon::xkb::{self, keysyms as key};

use crate::binding::{ALT, BindingKey, BindingModifiers, CTRL, ModKey, SHIFT, SUPER};

const COMPOSITOR: u8 = 1 << 4;
const KEY_SPEC_LIMIT_BYTES: usize = 128;
pub(crate) const KEY_SEQUENCE_STEP_LIMIT: usize = 8;

#[derive(Clone, Copy)]
pub(crate) struct KeyTemplate {
    modifiers: u8,
    keysym: u32,
}

impl KeyTemplate {
    pub(crate) fn resolve(self, mod_key: ModKey) -> Result<BindingKey, String> {
        let mut modifiers = self.modifiers;
        if modifiers & COMPOSITOR != 0 {
            modifiers &= !COMPOSITOR;
            if modifiers & mod_key.bit() != 0 {
                return Err("MOD duplicates the configured modifier".to_owned());
            }
            modifiers |= mod_key.bit();
        }
        Ok(BindingKey::new(
            BindingModifiers::from_bits(modifiers),
            self.keysym,
        ))
    }
}

pub(crate) fn parse_sequence(spec: &str) -> Result<Vec<KeyTemplate>, String> {
    if spec.is_empty() || spec.len() > KEY_SPEC_LIMIT_BYTES {
        return Err(format!(
            "key specification must contain 1..={KEY_SPEC_LIMIT_BYTES} bytes"
        ));
    }

    let mut sequence = Vec::new();
    for combo in spec.split_whitespace() {
        if sequence.len() == KEY_SEQUENCE_STEP_LIMIT {
            return Err(format!(
                "key sequence must contain 1..={KEY_SEQUENCE_STEP_LIMIT} steps"
            ));
        }
        sequence.push(parse_key(combo)?);
    }
    if sequence.is_empty() {
        return Err("key sequence must contain at least one step".to_owned());
    }
    Ok(sequence)
}

fn parse_key(spec: &str) -> Result<KeyTemplate, String> {
    let mut parts = spec.split('+').collect::<Vec<_>>();
    let Some(key_name) = parts.pop() else {
        return Err("key specification is empty".to_owned());
    };
    if key_name.is_empty() {
        return Err("key specification has an empty key name".to_owned());
    }

    let mut modifiers = 0;
    for modifier in parts {
        let bit = modifier_bit(modifier).ok_or_else(|| format!("unknown modifier `{modifier}`"))?;
        if modifiers & bit != 0 {
            return Err(format!("duplicate modifier `{modifier}`"));
        }
        modifiers |= bit;
    }

    let keysym = xkb::keysym_from_name(key_name, xkb::KEYSYM_CASE_INSENSITIVE).raw();
    if keysym == key::KEY_NoSymbol {
        return Err(format!("unknown key `{key_name}`"));
    }
    Ok(KeyTemplate { modifiers, keysym })
}

fn modifier_bit(name: &str) -> Option<u8> {
    if name.eq_ignore_ascii_case("mod") {
        Some(COMPOSITOR)
    } else if name.eq_ignore_ascii_case("ctrl") || name.eq_ignore_ascii_case("control") {
        Some(CTRL)
    } else if name.eq_ignore_ascii_case("shift") {
        Some(SHIFT)
    } else if name.eq_ignore_ascii_case("alt") || name.eq_ignore_ascii_case("mod1") {
        Some(ALT)
    } else if name.eq_ignore_ascii_case("super")
        || name.eq_ignore_ascii_case("logo")
        || name.eq_ignore_ascii_case("mod4")
        || name.eq_ignore_ascii_case("win")
    {
        Some(SUPER)
    } else {
        None
    }
}
