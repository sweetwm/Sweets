use xkbcommon::xkb::{self, keysyms as key};

use crate::binding::{BindingKey, BindingTrigger, ModKey, modifier::ModifierTemplate};

const KEY_SPEC_LIMIT_BYTES: usize = 128;
pub(crate) const KEY_SEQUENCE_STEP_LIMIT: usize = 8;

#[derive(Clone, Copy)]
pub(crate) struct KeyTemplate {
    modifiers: ModifierTemplate,
    keysym: u32,
}

impl KeyTemplate {
    pub(crate) fn resolve(self, mod_key: ModKey) -> Result<BindingTrigger, String> {
        Ok(BindingTrigger::Key(BindingKey::new(
            self.modifiers.resolve(mod_key)?,
            self.keysym,
        )))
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

    let modifiers = ModifierTemplate::parse(parts)?;
    let keysym = xkb::keysym_from_name(key_name, xkb::KEYSYM_CASE_INSENSITIVE).raw();
    if keysym == key::KEY_NoSymbol {
        return Err(format!("unknown key `{key_name}`"));
    }
    Ok(KeyTemplate { modifiers, keysym })
}
