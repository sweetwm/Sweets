use xkbcommon::xkb::{self, keysyms as key};

use crate::binding::{
    BindingKey, BindingKeyCode, BindingLayout, BindingTrigger, ModKey, modifier::ModifierTemplate,
};

const KEY_SPEC_LIMIT_BYTES: usize = 128;
pub(crate) const KEY_SEQUENCE_STEP_LIMIT: usize = 8;

#[derive(Clone, Copy)]
pub(crate) struct KeyTemplate {
    modifiers: ModifierTemplate,
    target: KeyTarget,
}

#[derive(Clone, Copy)]
enum KeyTarget {
    Keysym(u32),
    Code(u32),
}

impl KeyTemplate {
    pub(crate) fn resolve(
        self,
        mod_key: ModKey,
        layout: BindingLayout,
    ) -> Result<BindingTrigger, String> {
        let modifiers = self.modifiers.resolve(mod_key)?;
        Ok(match self.target {
            KeyTarget::Keysym(keysym) => {
                BindingTrigger::Key(BindingKey::with_layout(modifiers, keysym, layout))
            }
            KeyTarget::Code(_) if layout == BindingLayout::Current => {
                return Err(
                    "layout_dependent requires keysym triggers, not code: triggers".to_owned(),
                );
            }
            KeyTarget::Code(code) => BindingTrigger::KeyCode(BindingKeyCode::new(modifiers, code)),
        })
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
    if key_name
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("code:"))
    {
        let digits = &key_name[5..];
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("key code must be a decimal XKB keycode from 8 to 255".to_owned());
        }
        let code = digits
            .parse::<u32>()
            .map_err(|_| "key code must be a decimal XKB keycode from 8 to 255".to_owned())?;
        if !(8..=255).contains(&code) {
            return Err("key code must be a decimal XKB keycode from 8 to 255".to_owned());
        }
        return Ok(KeyTemplate {
            modifiers,
            target: KeyTarget::Code(code),
        });
    }
    let keysym = xkb::keysym_from_name(key_name, xkb::KEYSYM_CASE_INSENSITIVE).raw();
    if keysym == key::KEY_NoSymbol {
        return Err(format!("unknown key `{key_name}`"));
    }
    Ok(KeyTemplate {
        modifiers,
        target: KeyTarget::Keysym(keysym),
    })
}
