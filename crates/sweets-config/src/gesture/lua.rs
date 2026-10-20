use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use super::{GESTURE_LIMIT, GestureAction, GestureBinding, GestureDirection, GestureSettings};
use crate::{
    ModKey,
    binding::{DeclaredAction, ModifierTemplate},
    lua::{
        Candidate, boolean_value, for_each_field, integer_value, number_value, schema_error,
        string_value,
    },
};

struct GestureTemplate {
    layer: usize,
    fingers: u8,
    direction: GestureDirection,
    modifiers: ModifierTemplate,
    action: TemplateAction,
}

enum TemplateAction {
    Workspace,
    ScrollStrip,
    Overview,
    Binding(DeclaredAction),
}

#[derive(Default)]
pub(crate) struct GestureBuilder {
    settings: GestureSettings,
    declarations: Vec<GestureTemplate>,
    layer: usize,
    settings_seen: bool,
}

impl GestureBuilder {
    pub(crate) fn begin_layer(&mut self) {
        self.layer = self.layer.saturating_add(1);
        self.settings_seen = false;
    }

    pub(crate) fn finish(
        self,
        mod_key: ModKey,
        mode_index: impl Fn(&str) -> Option<crate::BindingModeIndex>,
    ) -> Result<crate::GestureConfig, (usize, String)> {
        let mut bindings = Vec::with_capacity(self.declarations.len());
        for declaration in self.declarations {
            let modifiers = declaration
                .modifiers
                .resolve(mod_key)
                .map_err(|error| (declaration.layer, error))?;
            let action = match declaration.action {
                TemplateAction::Workspace => GestureAction::Workspace,
                TemplateAction::ScrollStrip => GestureAction::ScrollStrip,
                TemplateAction::Overview => GestureAction::Overview,
                TemplateAction::Binding(action) => GestureAction::Discrete(
                    action
                        .resolve(&|name| {
                            mode_index(name).ok_or_else(|| {
                                format!("gesture names unknown binding mode `{name}`")
                            })
                        })
                        .map_err(|error| (declaration.layer, error))?,
                ),
            };
            bindings.push(GestureBinding::new(
                declaration.fingers,
                declaration.direction,
                modifiers,
                action,
            ));
        }
        Ok(crate::GestureConfig::new(self.settings, bindings))
    }
}

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    let declaration_candidate = Rc::clone(&candidate);
    sweets.set(
        "gesture",
        lua.create_function(move |_, table: Table| {
            let declaration = parse_declaration(table)?;
            let mut candidate = declaration_candidate.borrow_mut();
            let builder = candidate.gesture_builder_mut();
            if builder.declarations.len() == GESTURE_LIMIT {
                return Err(schema_error(format!(
                    "gesture declaration count exceeds the {GESTURE_LIMIT}-entry limit"
                )));
            }
            builder.declarations.push(GestureTemplate {
                layer: builder.layer,
                ..declaration
            });
            Ok(())
        })?,
    )?;

    sweets.set(
        "gestures",
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            let builder = candidate.gesture_builder_mut();
            if builder.settings_seen {
                return Err(schema_error(
                    "sweets.gestures may be declared only once per layer",
                ));
            }
            builder.settings_seen = true;
            parse_settings(table, &mut builder.settings)
        })?,
    )
}

fn parse_declaration(table: Table) -> mlua::Result<GestureTemplate> {
    for_each_field(table.clone(), "gesture", |key, _| match key.as_str() {
        "fingers" | "direction" | "action" | "mods" | "argument" | "command" => Ok(()),
        _ => Err(schema_error(format!("unknown gesture field `{key}`"))),
    })?;
    let fingers = integer_value(table.raw_get("fingers")?, "gesture.fingers", 2, 5)? as u8;
    let direction_name = string_value(table.raw_get("direction")?, "gesture.direction")?;
    let direction = GestureDirection::parse(&direction_name).ok_or_else(|| {
        schema_error("gesture.direction must be horizontal, vertical, left, right, up, or down")
    })?;
    let action_value = table.raw_get::<Value>("action")?;
    let action = if let Value::Table(actions) = action_value {
        reject_action_argument(&table, "actions")?;
        TemplateAction::Binding(crate::binding::lua::parse_action_list(actions)?)
    } else {
        let action_name = string_value(action_value, "gesture.action")?;
        if action_name.eq_ignore_ascii_case("workspace") {
            reject_action_argument(&table, &action_name)?;
            TemplateAction::Workspace
        } else if action_name.eq_ignore_ascii_case("scroll_strip") {
            reject_action_argument(&table, &action_name)?;
            TemplateAction::ScrollStrip
        } else if action_name.eq_ignore_ascii_case("overview") {
            reject_action_argument(&table, &action_name)?;
            if !matches!(
                direction,
                GestureDirection::Vertical | GestureDirection::Up | GestureDirection::Down
            ) {
                return Err(schema_error(
                    "gesture action `overview` requires vertical, up, or down direction",
                ));
            }
            TemplateAction::Overview
        } else {
            let argument = action_argument(&table)?;
            let action = crate::binding::lua::parse_action(&action_name, argument)?;
            if matches!(
                action,
                DeclaredAction::Action(
                    crate::BindingAction::MoveWindow | crate::BindingAction::ResizeWindow { .. }
                )
            ) {
                return Err(schema_error(
                    "gesture actions cannot start an interactive pointer grab",
                ));
            }
            TemplateAction::Binding(action)
        }
    };
    if matches!(&action, TemplateAction::Binding(action) if action.contains_noop()) {
        return Err(schema_error(
            "noop requires a press-triggered keyboard binding",
        ));
    }
    let modifiers = match table.raw_get::<Value>("mods")? {
        Value::Nil => ModifierTemplate::parse(std::iter::empty::<&str>()),
        value => {
            let spec = string_value(value, "gesture.mods")?;
            ModifierTemplate::parse(spec.split('+'))
        }
    }
    .map_err(schema_error)?;
    Ok(GestureTemplate {
        layer: 0,
        fingers,
        direction,
        modifiers,
        action,
    })
}

fn action_argument(table: &Table) -> mlua::Result<Value> {
    let argument = table.raw_get::<Value>("argument")?;
    let command = table.raw_get::<Value>("command")?;
    match (&argument, &command) {
        (Value::Nil, _) => Ok(command),
        (_, Value::Nil) => Ok(argument),
        _ => Err(schema_error(
            "gesture may declare only one of argument and command",
        )),
    }
}

fn reject_action_argument(table: &Table, action: &str) -> mlua::Result<()> {
    if !matches!(table.raw_get::<Value>("argument")?, Value::Nil)
        || !matches!(table.raw_get::<Value>("command")?, Value::Nil)
    {
        return Err(schema_error(format!(
            "gesture action `{action}` does not take argument or command"
        )));
    }
    Ok(())
}

fn parse_settings(table: Table, settings: &mut GestureSettings) -> mlua::Result<()> {
    for_each_field(table, "gestures", |key, value| match key.as_str() {
        "swipe_distance" => {
            let distance = integer_value(
                value,
                "gestures.swipe_distance",
                i32::from(GestureSettings::MIN_SWIPE_DISTANCE),
                i32::from(GestureSettings::MAX_SWIPE_DISTANCE),
            )?;
            settings.set_swipe_distance(distance as u16);
            Ok(())
        }
        "cancel_ratio" => {
            let ratio = number_value(value, "gestures.cancel_ratio")?;
            if !(0.0..=1.0).contains(&ratio) {
                return Err(schema_error(
                    "gestures.cancel_ratio must be between 0 and 1",
                ));
            }
            settings.set_cancel_ratio(ratio);
            Ok(())
        }
        "min_speed_to_force" => {
            let speed = integer_value(
                value,
                "gestures.min_speed_to_force",
                0,
                i32::from(GestureSettings::MAX_MIN_SPEED_TO_FORCE),
            )?;
            settings.set_min_speed_to_force(speed as u16);
            Ok(())
        }
        "natural" => {
            settings.set_natural(boolean_value(value, "gestures.natural")?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown gestures field `{key}`"))),
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::BindingModifiers;

    fn config(source: &str) -> crate::Config {
        crate::load_source(Path::new("/test/sweets.lua"), source.as_bytes())
            .expect("gesture configuration should load")
    }

    #[test]
    fn declarations_and_settings_are_typed() {
        let config = config(
            r#"
                sweets.general({ mod_key = "ALT" })
                sweets.gesture({ fingers = 3, direction = "horizontal", action = "workspace", mods = "MOD+Shift" })
                sweets.gesture({ fingers = 4, direction = "down", action = "spawn", command = { "fuzzel" } })
                sweets.gesture({ fingers = 3, direction = "vertical", action = "overview" })
                sweets.gestures({ swipe_distance = 420, cancel_ratio = 0.35, min_speed_to_force = 20, natural = false })
            "#,
        );
        assert_eq!(config.gestures().bindings().len(), 3);
        assert_eq!(
            config.gestures().bindings()[2].action(),
            &crate::GestureAction::Overview
        );
        assert_eq!(config.gestures().settings().swipe_distance(), 420.0);
        assert_eq!(config.gestures().settings().cancel_ratio(), 0.35);
        assert!(!config.gestures().settings().natural());
        assert_eq!(
            config.gestures().bindings()[0].modifiers(),
            BindingModifiers::new(false, true, true, false)
        );
    }

    #[test]
    fn invalid_declarations_are_rejected() {
        for source in [
            r#"sweets.gesture({ fingers = 1, direction = "left", action = "close" })"#,
            r#"sweets.gesture({ fingers = 3, direction = "diagonal", action = "close" })"#,
            r#"sweets.gesture({ fingers = 3, direction = "left", action = "move_window" })"#,
            r#"sweets.gestures({ cancel_ratio = 1.1 })"#,
            r#"sweets.gesture({ fingers = 3, direction = "horizontal", action = "overview" })"#,
            r#"sweets.gesture({ fingers = 3, direction = "up", action = "overview", argument = 2 })"#,
        ] {
            assert!(crate::load_source(Path::new("/test/sweets.lua"), source.as_bytes()).is_err());
        }
    }
}
