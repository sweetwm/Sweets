use crate::binding::{
    BindingButton, BindingScroll, BindingTrigger, ModKey, ScrollDirection,
    modifier::ModifierTemplate,
};

const POINTER_SPEC_LIMIT_BYTES: usize = 128;

/// evdev button codes reachable from a specification
const BUTTON_NAMES: [(&str, u32); 8] = [
    ("btn_left", 0x110),
    ("btn_right", 0x111),
    ("btn_middle", 0x112),
    ("btn_side", 0x113),
    ("btn_extra", 0x114),
    ("btn_forward", 0x115),
    ("btn_back", 0x116),
    ("btn_task", 0x117),
];

const SCROLL_NAMES: [(&str, ScrollDirection); 4] = [
    ("scrollup", ScrollDirection::Up),
    ("scrolldown", ScrollDirection::Down),
    ("scrollleft", ScrollDirection::Left),
    ("scrollright", ScrollDirection::Right),
];

/// which trigger kind a specification names, decided by its final component
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TriggerKind {
    Key,
    Button,
    Scroll,
}

/// classifies a specification without resolving `MOD`
pub(crate) fn classify(spec: &str) -> TriggerKind {
    let mut tokens = spec.split_whitespace();
    let (Some(token), None) = (tokens.next(), tokens.next()) else {
        return TriggerKind::Key;
    };
    let Some(name) = token.rsplit('+').next() else {
        return TriggerKind::Key;
    };
    if button_code(name).is_some() {
        TriggerKind::Button
    } else if scroll_direction(name).is_some() {
        TriggerKind::Scroll
    } else {
        TriggerKind::Key
    }
}

/// one pointer combination, before `MOD` is resolved
#[derive(Clone, Copy)]
pub(crate) struct PointerTemplate {
    modifiers: ModifierTemplate,
    target: PointerTarget,
}

#[derive(Clone, Copy)]
enum PointerTarget {
    Button(u32),
    Scroll(ScrollDirection),
}

impl PointerTemplate {
    pub(crate) fn resolve(self, mod_key: ModKey) -> Result<BindingTrigger, String> {
        let modifiers = self.modifiers.resolve(mod_key)?;
        Ok(match self.target {
            PointerTarget::Button(button) => {
                BindingTrigger::Button(BindingButton::new(modifiers, button))
            }
            PointerTarget::Scroll(direction) => {
                BindingTrigger::Scroll(BindingScroll::new(modifiers, direction))
            }
        })
    }
}

/// parses one mouse button specification, for example `MOD+BTN_LEFT`
pub(crate) fn parse_button(spec: &str) -> Result<PointerTemplate, String> {
    let (modifiers, name) = split(spec, "mouse button")?;
    let button = button_code(name).ok_or_else(|| {
        format!(
            "unknown mouse button `{name}`, expected one of {}",
            button_names()
        )
    })?;
    Ok(PointerTemplate {
        modifiers,
        target: PointerTarget::Button(button),
    })
}

/// parses one scroll specification, for example `MOD+ScrollDown`
pub(crate) fn parse_scroll(spec: &str) -> Result<PointerTemplate, String> {
    let (modifiers, name) = split(spec, "scroll")?;
    let direction = scroll_direction(name).ok_or_else(|| {
        format!(
            "unknown scroll direction `{name}`, expected ScrollUp, ScrollDown, \
             ScrollLeft, or ScrollRight"
        )
    })?;
    Ok(PointerTemplate {
        modifiers,
        target: PointerTarget::Scroll(direction),
    })
}

fn split<'spec>(spec: &'spec str, owner: &str) -> Result<(ModifierTemplate, &'spec str), String> {
    if spec.is_empty() || spec.len() > POINTER_SPEC_LIMIT_BYTES {
        return Err(format!(
            "{owner} specification must contain 1..={POINTER_SPEC_LIMIT_BYTES} bytes"
        ));
    }
    if spec.split_whitespace().nth(1).is_some() {
        return Err(format!(
            "{owner} specification must be a single combination"
        ));
    }
    let mut parts = spec.split('+').collect::<Vec<_>>();
    let Some(name) = parts.pop().filter(|name| !name.is_empty()) else {
        return Err(format!("{owner} specification has an empty name"));
    };
    Ok((ModifierTemplate::parse(parts)?, name))
}

pub(crate) fn button_code(name: &str) -> Option<u32> {
    BUTTON_NAMES
        .iter()
        .find(|(candidate, _)| name.eq_ignore_ascii_case(candidate))
        .map(|(_, code)| *code)
}

fn scroll_direction(name: &str) -> Option<ScrollDirection> {
    SCROLL_NAMES
        .iter()
        .find(|(candidate, _)| name.eq_ignore_ascii_case(candidate))
        .map(|(_, direction)| *direction)
}

/// the name a specification spells one button code with
pub(crate) fn button_name(code: u32) -> Option<&'static str> {
    BUTTON_NAMES
        .iter()
        .find(|(_, candidate)| *candidate == code)
        .map(|(name, _)| *name)
}

pub(crate) fn button_names() -> String {
    BUTTON_NAMES
        .iter()
        .map(|(name, _)| name.to_uppercase())
        .collect::<Vec<_>>()
        .join(", ")
}
