use crate::binding::{
    ALT, BindingModifiers, CTRL, ISO_LEVEL3_SHIFT, ISO_LEVEL5_SHIFT, ModKey, SHIFT, SUPER,
};

/// placeholder bit for `MOD`, replaced by the configured modifier
const COMPOSITOR: u8 = 1 << 6;

/// modifier bits parsed from a specification, before `MOD`
#[derive(Clone, Copy)]
pub(crate) struct ModifierTemplate(u8);

impl ModifierTemplate {
    pub(crate) fn parse<'spec>(
        names: impl IntoIterator<Item = &'spec str>,
    ) -> Result<Self, String> {
        let mut modifiers = 0;
        for name in names {
            let bit = modifier_bit(name).ok_or_else(|| format!("unknown modifier `{name}`"))?;
            if modifiers & bit != 0 {
                return Err(format!("duplicate modifier `{name}`"));
            }
            modifiers |= bit;
        }
        Ok(Self(modifiers))
    }

    pub(crate) fn resolve(self, mod_key: ModKey) -> Result<BindingModifiers, String> {
        let mut modifiers = self.0;
        if modifiers & COMPOSITOR != 0 {
            modifiers &= !COMPOSITOR;
            if modifiers & mod_key.bit() != 0 {
                return Err("MOD duplicates the configured modifier".to_owned());
            }
            modifiers |= mod_key.bit();
        }
        Ok(BindingModifiers::from_bits(modifiers))
    }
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
    } else if name.eq_ignore_ascii_case("altgr")
        || name.eq_ignore_ascii_case("iso_level3_shift")
        || name.eq_ignore_ascii_case("mod5")
    {
        Some(ISO_LEVEL3_SHIFT)
    } else if name.eq_ignore_ascii_case("iso_level5_shift") {
        Some(ISO_LEVEL5_SHIFT)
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
