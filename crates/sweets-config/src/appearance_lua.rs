use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table};

use crate::{
    AppearancePolicy, AppearanceRule, BlurMode, ViewOpacity,
    lua::{Candidate, boolean_value, for_each_field, number_value, schema_error, string_value},
    rule_lua::{MatcherBuilder, table_value},
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "appearance_rule",
        lua.create_function(move |_, mut arguments: MultiValue| {
            if arguments.len() != 1 {
                return Err(schema_error(
                    "sweets.appearance_rule expects exactly one rule table",
                ));
            }
            let table = table_value(
                arguments
                    .pop_front()
                    .ok_or_else(|| schema_error("sweets.appearance_rule requires a rule table"))?,
                "appearance rule",
            )?;
            let rule = parse_rule(table)?;
            candidate
                .borrow_mut()
                .appearance_rule_builder_mut()
                .push(rule)
                .map_err(schema_error)
        })?,
    )
}

fn parse_rule(table: Table) -> mlua::Result<AppearanceRule> {
    let mut matcher = MatcherBuilder::default();
    let mut opacity = None;
    let mut blur = None;
    let mut blur_mode = None;

    for_each_field(table, "appearance rule", |key, value| {
        if matcher.parse_field(&key, &value, "appearance rule")? {
            return Ok(());
        }
        match key.as_str() {
            "opacity" => {
                let value = number_value(value, "appearance rule opacity")?;
                opacity = Some(ViewOpacity::new(value).ok_or_else(|| {
                    schema_error("appearance rule opacity must be finite and between 0.0 and 1.0")
                })?);
                Ok(())
            }
            "blur" => {
                blur = Some(boolean_value(value, "appearance rule blur")?);
                Ok(())
            }
            "blur_mode" => {
                let value = string_value(value, "appearance rule blur_mode")?;
                let mode = BlurMode::parse(&value).ok_or_else(|| {
                    schema_error("appearance rule blur_mode must be optimized or scene")
                })?;
                if mode == BlurMode::Optimized {
                    return Err(schema_error(
                        "appearance rule blur_mode optimized is not available yet; use scene",
                    ));
                }
                blur_mode = Some(mode);
                Ok(())
            }
            _ => Err(schema_error(format!(
                "unknown appearance rule field `{key}`"
            ))),
        }
    })?;

    let matcher = matcher.finish("appearance rule")?;
    if opacity.is_none() && blur.is_none() && blur_mode.is_none() {
        return Err(schema_error(
            "appearance rule requires at least one appearance property",
        ));
    }
    Ok(AppearanceRule::new(
        matcher,
        AppearancePolicy::new(opacity, blur, blur_mode),
    ))
}
