use std::time::Duration;

use mlua::Value;

use super::{BindingAction, DeclaredAction, lua::parse_action, lua::parse_action_list};
use crate::lua::{for_each_field, integer_value, schema_error, string_value};

/// alternate action selected when a keyboard binding reaches its hold deadline
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BindingHold {
    pub(super) after: Duration,
    pub(super) action: BindingAction,
}

impl BindingHold {
    /// time from the consumed press to the hold action
    pub fn after(&self) -> Duration {
        self.after
    }

    /// action run once instead of the short-press action
    pub fn action(&self) -> &BindingAction {
        &self.action
    }
}

pub(super) struct DeclaredHold {
    pub(super) after: Duration,
    pub(super) action: DeclaredAction,
}

pub(super) fn parse(value: Value) -> mlua::Result<DeclaredHold> {
    let Value::Table(table) = value else {
        return Err(schema_error("binding hold must be a table"));
    };
    let mut after = None;
    let mut action = Value::Nil;
    let mut argument = Value::Nil;
    for_each_field(table, "binding hold", |key, value| {
        match key.as_str() {
            "after" => {
                after =
                    Some(Duration::from_millis(
                        integer_value(value, "binding hold after", 1, 5_000)? as u64,
                    ));
            }
            "action" => action = value,
            "argument" => argument = value,
            _ => return Err(schema_error(format!("unknown binding hold field `{key}`"))),
        }
        Ok(())
    })?;
    let after = after
        .ok_or_else(|| schema_error("binding hold requires after in 1..=5000 milliseconds"))?;
    let action = match action {
        Value::Table(table) => {
            if !argument.is_nil() {
                return Err(schema_error(
                    "binding hold action list cannot have an argument",
                ));
            }
            parse_action_list(table)?
        }
        value => parse_action(&string_value(value, "binding hold action")?, argument)?,
    };
    Ok(DeclaredHold { after, action })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    fn load(source: &str) -> Result<crate::Config, String> {
        crate::load_source(Path::new("/test/hold.lua"), source.as_bytes())
            .map_err(|error| error.to_string())
    }

    #[test]
    fn hold_validation_keeps_timed_actions_inside_the_keyboard_security_boundary() {
        for options in [
            "repeating = true",
            "on = \"release\"",
            "allow_when_locked = true",
        ] {
            let source = format!(
                r#"sweets.bind("F10", "spawn", {{ "true" }}, {{ {options}, hold = {{ after = 500, action = "spawn", argument = {{ "true" }} }} }})"#
            );
            assert!(load(&source).is_err(), "{source}");
        }
        for source in [
            r#"sweets.bind_mouse("BTN_SIDE", "close", {hold={after=500,action="close"}})"#,
            r#"sweets.bind("F10 F11", "close", {hold={after=500,action="close"}})"#,
            r#"sweets.bind("F10", "close", {hold={after=500,action="move_window"}})"#,
            r#"sweets.bind("F10", "close", {hold={after=0,action="close"}})"#,
            r#"sweets.bind("F10", "close", {hold={after=5001,action="close"}})"#,
            r#"sweets.bind("F10", "close", {hold={after=1.5,action="close"}})"#,
            r#"sweets.bind("F10", "close", {hold={action="close"}})"#,
            r#"sweets.bind("F10", "close", {hold={after=500}})"#,
            r#"sweets.bind("F10", "close", {hold={after=500,action="close",typo=true}})"#,
            r#"sweets.bind("F10", "close", {all_modes=true,hold={after=500,action="mode",argument="resize"}})
                sweets.mode("resize",function() sweets.bind("Escape","mode","default") end)"#,
        ] {
            assert!(load(source).is_err(), "accepted {source}");
        }
    }

    #[test]
    fn hold_actions_resolve_modes_names_and_reload_equality() {
        let source = r#"
            sweets.bind("F10", "noop", {hold={after=500,action="mode",argument="resize"}})
            sweets.mode("resize",function()
                sweets.bind("F10", "noop", {hold={after=500,action="mode",argument="default"}})
            end)
            sweets.bind("F11", "noop", {hold={after=500,action={{"special_toggle","music"},{"center_window"}}}})
        "#;
        let config = load(source).expect("typed hold actions");
        assert!(
            config
                .special_names()
                .iter()
                .any(|name| name.as_str() == "music")
        );
        assert_ne!(
            config.bindings(),
            load(&source.replace("after=500", "after=501"))
                .expect("changed deadline")
                .bindings()
        );
        assert_ne!(
            config.bindings(),
            load(&source.replace("center_window", "toggle_pin"))
                .expect("changed alternate action")
                .bindings()
        );
        assert_eq!(
            config.bindings(),
            load(source).expect("same candidate").bindings()
        );
    }
}
