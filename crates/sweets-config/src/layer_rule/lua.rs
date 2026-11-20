use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table};

use crate::{
    AppearancePolicy, BlurIgnoreAlpha, BlurMode, LayerKind, LayerRule, LayerRuleMatcher,
    LayerRulePredicates, PopupAppearancePolicy, SlideOrigin, ViewOpacity,
    layer_rule::LayerAnimationPolicy,
    lua::{Candidate, boolean_value, for_each_field, number_value, schema_error, string_value},
    rule::lua::{parse_clauses, table_value},
    string_match::string_match_value,
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    sweets.set(
        "layer_rule",
        lua.create_function(move |_, mut arguments: MultiValue| {
            if arguments.len() != 1 {
                return Err(schema_error(
                    "sweets.layer_rule expects exactly one rule table",
                ));
            }
            let table = table_value(
                arguments
                    .pop_front()
                    .ok_or_else(|| schema_error("sweets.layer_rule requires a rule table"))?,
                "layer rule",
            )?;
            let rule = parse_rule(table)?;
            candidate
                .borrow_mut()
                .layer_rule_builder_mut()
                .push(rule)
                .map_err(schema_error)
        })?,
    )
}

fn parse_rule(table: Table) -> mlua::Result<LayerRule> {
    let mut require = LayerRulePredicates::default();
    let mut exclude = Vec::new();
    let mut opacity = None;
    let mut blur = None;
    let mut blur_mode = None;
    let mut blur_ignore_alpha = None;
    let mut shadow = None;
    let mut dim_around = None;
    let mut corner_radius = None;
    let mut animation = None;
    let mut animation_direction = None;
    let mut animation_distance = None;
    let mut block_out = crate::appearance::BlockOutOverride::default();
    let mut popup_policy = PopupAppearancePolicy::default();

    for_each_field(table, "layer rule", |key, value| match key.as_str() {
        "namespace" | "layer" => parse_predicate(&mut require, &key, value, "layer rule"),
        "exclude" => {
            exclude = parse_clauses(value, "layer rule exclude", |table, context| {
                let mut clause = LayerRulePredicates::default();
                for_each_field(table, context, |key, value| {
                    parse_predicate(&mut clause, &key, value, context)
                })?;
                if clause.is_empty() {
                    return Err(schema_error(format!(
                        "{context} requires at least one matcher"
                    )));
                }
                Ok(clause)
            })?;
            Ok(())
        }
        "opacity" => {
            let value = number_value(value, "layer rule opacity")?;
            opacity = Some(ViewOpacity::new(value).ok_or_else(|| {
                schema_error("layer rule opacity must be finite and between 0.0 and 1.0")
            })?);
            Ok(())
        }
        "blur" => {
            blur = Some(boolean_value(value, "layer rule blur")?);
            Ok(())
        }
        "blur_mode" => {
            let value = string_value(value, "layer rule blur_mode")?;
            blur_mode =
                Some(BlurMode::parse(&value).ok_or_else(|| {
                    schema_error("layer rule blur_mode must be optimized or scene")
                })?);
            Ok(())
        }
        "blur_ignore_alpha" => {
            let value = number_value(value, "layer rule blur_ignore_alpha")?;
            blur_ignore_alpha = Some(BlurIgnoreAlpha::new(value).ok_or_else(|| {
                schema_error("layer rule blur_ignore_alpha must be finite and between 0.0 and 1.0")
            })?);
            Ok(())
        }
        "shadow" => {
            shadow = Some(boolean_value(value, "layer rule shadow")?);
            Ok(())
        }
        "dim_around" => {
            dim_around = Some(crate::appearance::lua::parse_dim_around(
                value,
                "layer rule dim_around",
            )?);
            Ok(())
        }
        "corner_radius" => {
            corner_radius = Some(crate::window::lua::parse_corner_radius(
                value,
                "layer rule corner_radius",
            )?);
            Ok(())
        }
        "animation" => {
            animation = Some(boolean_value(value, "layer rule animation")?);
            Ok(())
        }
        "animation_direction" => {
            let value = string_value(value, "layer rule animation_direction")?;
            animation_direction = Some(SlideOrigin::parse(&value).ok_or_else(|| {
                schema_error(
                    "layer rule animation_direction must be auto, left, right, up, or down",
                )
            })?);
            Ok(())
        }
        "animation_distance" => {
            animation_distance = Some(crate::animation::lua::parse_slide_distance(
                value,
                "layer rule animation_distance",
            )?);
            Ok(())
        }
        "block_out_style" => {
            block_out.style = Some(crate::appearance::lua::parse_block_out_style(
                value,
                "layer rule block_out_style",
            )?);
            Ok(())
        }
        "block_out_from" => {
            block_out.from = Some(crate::appearance::lua::parse_block_out_from(
                value,
                "layer rule block_out_from",
            )?);
            Ok(())
        }
        "popups" => {
            popup_policy = crate::appearance::lua::parse_popup_policy(value, "layer rule popups")?;
            Ok(())
        }
        _ => Err(schema_error(format!("unknown layer rule field `{key}`"))),
    })?;

    let matcher = LayerRuleMatcher::new(require, exclude).map_err(schema_error)?;
    // layer surfaces contribute only their own supported appearance fields
    let policy = AppearancePolicy::new(
        crate::OpacityStates {
            focused: opacity,
            unfocused: None,
            dragged: None,
            fullscreen: None,
        },
        None,
        crate::BorderOverride::default(),
        blur,
        blur_mode,
        shadow,
        None,
        None,
        block_out,
    )
    .with_dim_around(dim_around);
    let animation = LayerAnimationPolicy::new(animation, animation_direction, animation_distance);
    if policy.is_empty()
        && blur_ignore_alpha.is_none()
        && corner_radius.is_none()
        && animation.is_empty()
        && popup_policy.is_empty()
    {
        return Err(schema_error(
            "sweets.layer_rule requires at least one appearance property",
        ));
    }
    Ok(LayerRule::new(
        matcher,
        policy,
        blur_ignore_alpha,
        corner_radius,
        animation,
        popup_policy,
    ))
}

/// parses one layer-rule predicate into `target`.
fn parse_predicate(
    target: &mut LayerRulePredicates,
    key: &str,
    value: mlua::Value,
    context: &str,
) -> mlua::Result<()> {
    match key {
        "namespace" => {
            target.namespace = Some(string_match_value(value, &format!("{context} namespace"))?);
        }
        "layer" => {
            let value = string_value(value, &format!("{context} layer"))?;
            target.layer = Some(LayerKind::parse(&value).ok_or_else(|| {
                schema_error(format!(
                    "{context} layer must be background, bottom, top, or overlay"
                ))
            })?);
        }
        key => return Err(schema_error(format!("unknown {context} field `{key}`"))),
    }
    Ok(())
}
