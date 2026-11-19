use std::{cell::RefCell, rc::Rc, time::Duration};

use mlua::{Lua, MultiValue, Table, Value};

use super::{Corner, HOT_CORNER_LIMIT, HotCorner, HotCornerConfig};
use crate::{
    BindingAction,
    binding::DeclaredAction,
    lua::{Candidate, boolean_value, for_each_field, integer_value, schema_error, string_value},
};

struct Template {
    layer: usize,
    corner: Corner,
    action: DeclaredAction,
    size: u16,
    monitor: Option<crate::MonitorSelector>,
    fullscreen: bool,
    delay: Duration,
}

#[derive(Default)]
pub(crate) struct Builder {
    declarations: Vec<Template>,
    layer: usize,
}

impl Builder {
    pub(crate) fn begin_layer(&mut self) {
        self.layer = self.layer.saturating_add(1);
    }

    pub(crate) fn finish(
        self,
        mode_index: impl Fn(&str) -> Option<crate::BindingModeIndex>,
    ) -> Result<HotCornerConfig, (usize, String)> {
        let mut declarations = Vec::with_capacity(self.declarations.len());
        for declaration in self.declarations {
            let action = declaration
                .action
                .resolve(&|name| {
                    mode_index(name)
                        .ok_or_else(|| format!("hot_corner names unknown binding mode `{name}`"))
                })
                .map_err(|error| (declaration.layer, error))?;
            declarations.push(HotCorner::new(
                declaration.corner,
                action,
                declaration.size,
                declaration.monitor,
                declaration.fullscreen,
                declaration.delay,
            ));
        }
        Ok(HotCornerConfig::new(declarations))
    }
}

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "hot_corner",
        lua.create_function(move |_, args: MultiValue| {
            if !(2..=4).contains(&args.len()) {
                return Err(schema_error(
                    "hot_corner expects corner, action, optional argument, optional options",
                ));
            }
            let mut args = args.into_iter();
            let corner_name = string_value(
                args.next()
                    .ok_or_else(|| schema_error("hot_corner requires a corner"))?,
                "hot_corner corner",
            )?;
            let corner = Corner::parse(&corner_name).ok_or_else(|| {
                schema_error(
                    "hot_corner corner must be top-left, top-right, bottom-right, or bottom-left",
                )
            })?;
            let action_value = args
                .next()
                .ok_or_else(|| schema_error("hot_corner requires an action"))?;
            let (action, options) = match action_value {
                Value::Table(table) => {
                    (crate::binding::lua::parse_action_list(table)?, args.next())
                }
                value => {
                    let action_name = string_value(value, "hot_corner action")?;
                    let argument = args.next().unwrap_or(Value::Nil);
                    (
                        crate::binding::lua::parse_action(&action_name, argument)?,
                        args.next(),
                    )
                }
            };
            if action.contains_noop() {
                return Err(schema_error(
                    "noop requires a press-triggered keyboard binding",
                ));
            }
            if matches!(
                action,
                DeclaredAction::Action(
                    BindingAction::MoveWindow | BindingAction::ResizeWindow { .. }
                )
            ) {
                return Err(schema_error(
                    "hot_corner actions cannot start an interactive pointer grab",
                ));
            }
            let mut size = 8;
            let mut monitor = None;
            let mut fullscreen = false;
            let mut delay = Duration::ZERO;
            if let Some(options) = options {
                let Value::Table(options) = options else {
                    return Err(schema_error("hot_corner options must be a table"));
                };
                for_each_field(options, "hot_corner options", |key, value| {
                    match key.as_str() {
                        "size" => {
                            size = integer_value(value, "hot_corner.size", 1, 256)? as u16;
                            Ok(())
                        }
                        "monitor" => {
                            monitor = Some(crate::output::lua::parse_selector(value)?);
                            Ok(())
                        }
                        "fullscreen" => {
                            fullscreen = boolean_value(value, "hot_corner.fullscreen")?;
                            Ok(())
                        }
                        "delay" => {
                            let millis = integer_value(value, "hot_corner.delay", 0, 5000)?;
                            delay = Duration::from_millis(millis as u64);
                            Ok(())
                        }
                        _ => Err(schema_error(format!("unknown hot_corner option `{key}`"))),
                    }
                })?;
            }
            if args.next().is_some() {
                return Err(schema_error("hot_corner received too many arguments"));
            }
            let mut candidate = candidate.borrow_mut();
            let builder = candidate.hot_corner_builder_mut();
            if builder.declarations.len() == HOT_CORNER_LIMIT {
                return Err(schema_error(format!(
                    "hot_corner declaration count exceeds the {HOT_CORNER_LIMIT}-entry limit"
                )));
            }
            builder.declarations.push(Template {
                layer: builder.layer,
                corner,
                action,
                size,
                monitor,
                fullscreen,
                delay,
            });
            Ok(())
        })?,
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    fn load(source: &str) -> Result<crate::Config, crate::ConfigError> {
        crate::load_source(Path::new("/test/sweets.lua"), source.as_bytes())
    }

    #[test]
    fn positional_declarations_and_selector_are_typed() {
        let config = load(
            r#"
            sweets.hot_corner("top-left", "special_toggle", "notes")
            sweets.hot_corner("bottom-right", "spawn", { "fuzzel" }, {
                size = 4, monitor = { make = "DEL", model = "P2720" }, fullscreen = true, delay = 5000
            })
        "#,
        )
        .expect("valid hot corner declarations");
        let declarations = config.hot_corners().declarations();
        assert_eq!(declarations.len(), 2);
        assert_eq!(declarations[0].size(), 8);
        assert!(declarations[0].delay().is_zero());
        assert_eq!(declarations[1].size(), 4);
        assert_eq!(declarations[1].delay().as_millis(), 5000);
        assert!(declarations[1].fullscreen());
        assert!(matches!(
            declarations[1].monitor(),
            Some(crate::MonitorSelector::Description(_))
        ));
        assert_eq!(config.special_names().len(), 1);
        assert_eq!(config.special_names()[0].as_str(), "notes");
    }

    #[test]
    fn invalid_corner_policy_is_rejected() {
        for source in [
            r#"sweets.hot_corner("middle", "close")"#,
            r#"sweets.hot_corner("top-left", "move_window")"#,
            r#"sweets.hot_corner("top-left", "resize_window")"#,
            r#"sweets.hot_corner("top-left", "close", nil, { size = 0 })"#,
            r#"sweets.hot_corner("top-left", "close", nil, { size = 257 })"#,
            r#"sweets.hot_corner("top-left", "close", nil, { fullscreen = 1 })"#,
            r#"sweets.hot_corner("top-left", "close", nil, { delay = -1 })"#,
            r#"sweets.hot_corner("top-left", "close", nil, { delay = 5001 })"#,
            r#"sweets.hot_corner("top-left", "close", nil, { delay = 0.5 })"#,
            r#"sweets.hot_corner("top-left", "close", nil, { delay = "300" })"#,
            r#"sweets.hot_corner("top-left", "close", nil, { monitor = {} })"#,
            r#"sweets.hot_corner("top-left", "close", nil, { bogus = true })"#,
        ] {
            assert!(load(source).is_err(), "accepted {source}");
        }
    }

    #[test]
    fn declaration_limit_and_named_mode_resolution() {
        let source = r#"
            sweets.mode("launch", function()
                sweets.bind("Escape", "mode", "default")
            end)
            sweets.hot_corner("top-left", "mode", "launch")
        "#;
        assert!(load(source).is_ok());
        assert!(load(r#"sweets.hot_corner("top-left", "mode", "missing")"#).is_err());

        let one = "sweets.hot_corner(\"top-left\", \"close\")\n";
        assert!(load(&one.repeat(64)).is_ok());
        assert!(load(&one.repeat(65)).is_err());
    }
}
