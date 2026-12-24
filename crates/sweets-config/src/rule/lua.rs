use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, MultiValue, Table, Value};

use crate::{
    AppearancePolicy, BlurMode, DecorationPreference, IdleInhibitMode, OnActivate, OpeningPolicy,
    PopupAppearancePolicy, RuleLength, RuleMatcher, RulePosition, RulePredicates, RuleSize,
    SpecialName, ViewBackend, WindowAnchor, WindowGroupRule, WindowRule, WindowStacking,
    lua::{Candidate, boolean_value, for_each_field, integer_value, schema_error, string_value},
    string_match::string_match_value,
    window::lua::parse_corner_radius,
};

#[derive(Clone, Copy)]
enum RuleApi {
    Canonical,
    OpeningAdapter,
    AppearanceAdapter,
}

impl RuleApi {
    fn name(self) -> &'static str {
        match self {
            Self::Canonical => "window_rule",
            Self::OpeningAdapter => "rule",
            Self::AppearanceAdapter => "appearance_rule",
        }
    }

    fn context(self) -> &'static str {
        match self {
            Self::AppearanceAdapter => "appearance rule",
            Self::Canonical | Self::OpeningAdapter => "window rule",
        }
    }

    fn accepts_opening(self) -> bool {
        !matches!(self, Self::AppearanceAdapter)
    }

    fn accepts_appearance(self) -> bool {
        !matches!(self, Self::OpeningAdapter)
    }
}

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    install_api(lua, sweets, Rc::clone(&candidate), RuleApi::Canonical)?;
    install_api(lua, sweets, Rc::clone(&candidate), RuleApi::OpeningAdapter)?;
    install_api(lua, sweets, candidate, RuleApi::AppearanceAdapter)
}

fn install_api(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
    api: RuleApi,
) -> mlua::Result<()> {
    let name = api.name();
    sweets.set(
        name,
        lua.create_function(move |_, mut arguments: MultiValue| {
            if arguments.len() != 1 {
                return Err(schema_error(format!(
                    "sweets.{name} expects exactly one rule table"
                )));
            }
            let table = table_value(
                arguments
                    .pop_front()
                    .ok_or_else(|| schema_error(format!("sweets.{name} requires a rule table")))?,
                api.context(),
            )?;
            let rule = {
                let candidate = candidate.borrow();
                parse_rule(table, api, &candidate.curves)?
            };
            let mut candidate = candidate.borrow_mut();
            match api {
                RuleApi::Canonical => {}
                RuleApi::OpeningAdapter => candidate.mark_deprecated_rule_api(),
                RuleApi::AppearanceAdapter => {
                    candidate.mark_deprecated_appearance_rule_api();
                }
            }
            candidate
                .rule_builder_mut()
                .push(rule)
                .map_err(schema_error)
        })?,
    )
}

fn parse_rule(
    table: Table,
    api: RuleApi,
    curves: &crate::animation::curve::CurveRegistry,
) -> mlua::Result<WindowRule> {
    let mut matcher = MatcherBuilder::default();
    let mut workspace = None;
    let mut monitors = Vec::new();
    let mut special = None;
    let mut floating = None;
    let mut group = None;
    let mut pinned = None;
    let mut focus = None;
    let mut focus_on_hover = None;
    let mut decorations = None;
    let mut size = None;
    let mut min_size = None;
    let mut max_size = None;
    let mut position = None;
    let mut maximized = None;
    let mut fullscreen = None;
    let mut adaptive_sync = None;
    let mut tearing = None;
    let mut stacking = None;
    let mut corner_radius = None;
    let mut on_activate = None;
    let mut column_width = None;
    let mut scroll_factor = None;
    let mut touchpad_scroll_factor = None;
    let mut pinch_factor = None;
    let mut keep_aspect_ratio = None;
    let mut remember_geometry = None;
    let mut close_protection_ms = None;
    let mut animation = crate::WindowAnimationRule::default();
    let mut shortcuts_inhibit = None;
    let mut maximize_requests = None;
    let mut minimize_requests = None;
    let mut fullscreen_requests = None;
    let mut stacking_requests = None;
    let mut opacity = crate::OpacityStates::default();
    let mut dim_inactive = None;
    let mut dim_around = None;
    let mut border = crate::BorderOverride::default();
    let mut blur = None;
    let mut blur_mode = None;
    let mut shadow = None;
    let mut idle_inhibit = None;
    let mut render_unfocused = None;
    let mut block_out = crate::appearance::BlockOutOverride::default();
    let mut popup_policy = PopupAppearancePolicy::default();
    let mut opening_property = false;
    let mut appearance_property = false;

    for_each_field(table, api.context(), |key, value| {
        if matcher.parse_field(&key, &value, api.context())? {
            return Ok(());
        }
        match key.as_str() {
            "workspace" if api.accepts_opening() => {
                opening_property = true;
                workspace = Some(
                    integer_value(value, "window rule workspace", 1, 10)?
                        .try_into()
                        .map_err(|_| schema_error("window rule workspace is outside 1..=10"))?,
                );
                Ok(())
            }
            "monitor" if api.accepts_opening() => {
                opening_property = true;
                monitors = crate::output::lua::parse_monitor_preferences(value)?;
                Ok(())
            }
            "special" if api.accepts_opening() => {
                opening_property = true;
                let name = string_value(value, "window rule special")?;
                special = Some(SpecialName::parse(&name).ok_or_else(|| {
                    schema_error("window rule special must be a 1..=32 byte ASCII identifier")
                })?);
                Ok(())
            }
            "group" if api.accepts_opening() => {
                opening_property = true;
                group = Some(match value {
                    Value::Boolean(false) => WindowGroupRule::Never,
                    Value::Boolean(true) => WindowGroupRule::Join,
                    Value::String(text) if text.to_str()?.as_ref() == "new" => WindowGroupRule::New,
                    _ => {
                        return Err(schema_error(
                            "window rule group must be true, false, or new",
                        ));
                    }
                });
                Ok(())
            }
            "floating" if api.accepts_opening() => {
                opening_property = true;
                floating = Some(boolean_value(value, "window rule floating")?);
                Ok(())
            }
            "pin" if api.accepts_opening() => {
                opening_property = true;
                pinned = Some(boolean_value(value, "window rule pin")?);
                Ok(())
            }
            "focus" if api.accepts_opening() => {
                opening_property = true;
                focus = Some(boolean_value(value, "window rule focus")?);
                Ok(())
            }
            "decorations" if api.accepts_opening() => {
                opening_property = true;
                let value = string_value(value, "window rule decorations")?;
                decorations = Some(DecorationPreference::parse(&value).ok_or_else(|| {
                    schema_error("window rule decorations must be client or server")
                })?);
                Ok(())
            }
            "focus_on_hover" if api.accepts_opening() => {
                opening_property = true;
                focus_on_hover = Some(boolean_value(value, "window rule focus_on_hover")?);
                Ok(())
            }
            "size" if api.accepts_opening() => {
                opening_property = true;
                size = Some(parse_size(value, "window rule size")?);
                Ok(())
            }
            "min_size" if api.accepts_opening() => {
                opening_property = true;
                min_size = Some(parse_size(value, "window rule min_size")?);
                Ok(())
            }
            "max_size" if api.accepts_opening() => {
                opening_property = true;
                max_size = Some(parse_size(value, "window rule max_size")?);
                Ok(())
            }
            "position" if api.accepts_opening() => {
                opening_property = true;
                position = Some(parse_position(value, "window rule position")?);
                Ok(())
            }
            "maximized" if api.accepts_opening() => {
                opening_property = true;
                maximized = Some(boolean_value(value, "window rule maximized")?);
                Ok(())
            }
            "fullscreen" if api.accepts_opening() => {
                opening_property = true;
                fullscreen = Some(boolean_value(value, "window rule fullscreen")?);
                Ok(())
            }
            "tearing" if matches!(api, RuleApi::Canonical) => {
                tearing = Some(boolean_value(value, "window rule tearing")?);
                Ok(())
            }
            "adaptive_sync" if api.accepts_opening() => {
                opening_property = true;
                adaptive_sync = Some(boolean_value(value, "window rule adaptive_sync")?);
                Ok(())
            }
            "stacking" if api.accepts_opening() => {
                opening_property = true;
                stacking = Some(parse_stacking(value)?);
                Ok(())
            }
            "corner_radius" if api.accepts_opening() => {
                opening_property = true;
                corner_radius = Some(parse_corner_radius(value, "window rule corner_radius")?);
                Ok(())
            }
            "column_width" if api.accepts_opening() => {
                opening_property = true;
                column_width = Some(crate::scrolling::lua::column_width_value(
                    value,
                    "window rule column_width",
                )?);
                Ok(())
            }
            "scroll_factor" if api.accepts_opening() => {
                opening_property = true;
                scroll_factor = Some(crate::input::lua::parse_scroll_factor(
                    value,
                    "window rule scroll_factor",
                )?);
                Ok(())
            }
            "touchpad_scroll_factor" if api.accepts_opening() => {
                opening_property = true;
                touchpad_scroll_factor = Some(crate::input::lua::parse_scroll_factor(
                    value,
                    "window rule touchpad_scroll_factor",
                )?);
                Ok(())
            }
            "pinch_factor" if api.accepts_opening() => {
                opening_property = true;
                let field = "window rule pinch_factor";
                let value = crate::lua::number_value(value, field)?;
                pinch_factor = Some(crate::PinchFactor::new(value).ok_or_else(|| {
                    schema_error(format!(
                        "{field} must be finite and between {} and {}",
                        crate::PinchFactor::MIN,
                        crate::PinchFactor::MAX
                    ))
                })?);
                Ok(())
            }
            "keep_aspect_ratio" if api.accepts_opening() => {
                opening_property = true;
                keep_aspect_ratio = Some(boolean_value(value, "window rule keep_aspect_ratio")?);
                Ok(())
            }
            "remember_geometry" if api.accepts_opening() => {
                opening_property = true;
                remember_geometry = Some(boolean_value(value, "window rule remember_geometry")?);
                Ok(())
            }
            "close_protection_ms" if api.accepts_opening() => {
                opening_property = true;
                close_protection_ms = Some(integer_value(
                    value,
                    "window rule close_protection_ms",
                    0,
                    crate::CLOSE_PROTECTION_MAX_MS,
                )? as u16);
                Ok(())
            }
            "on_xdg_activate" if api.accepts_opening() => {
                opening_property = true;
                let value = string_value(value, "window rule on_xdg_activate")?;
                on_activate = Some(OnActivate::parse(&value).ok_or_else(|| {
                    schema_error("window rule on_xdg_activate must be ignore, set_urgent, or focus")
                })?);
                Ok(())
            }
            "animation" if api.accepts_opening() => {
                opening_property = true;
                animation = crate::animation::lua::parse_window_rule_animation(value, curves)?;
                Ok(())
            }
            "shortcuts_inhibit" if api.accepts_opening() => {
                opening_property = true;
                shortcuts_inhibit = Some(boolean_value(
                    value,
                    &format!("{} shortcuts_inhibit", api.context()),
                )?);
                Ok(())
            }
            "maximize_requests" if api.accepts_opening() => {
                opening_property = true;
                maximize_requests = Some(boolean_value(
                    value,
                    &format!("{} maximize_requests", api.context()),
                )?);
                Ok(())
            }
            "minimize_requests" if api.accepts_opening() => {
                opening_property = true;
                minimize_requests = Some(boolean_value(
                    value,
                    &format!("{} minimize_requests", api.context()),
                )?);
                Ok(())
            }
            "fullscreen_requests" if api.accepts_opening() => {
                opening_property = true;
                fullscreen_requests = Some(boolean_value(
                    value,
                    &format!("{} fullscreen_requests", api.context()),
                )?);
                Ok(())
            }
            "stacking_requests" if api.accepts_opening() => {
                opening_property = true;
                stacking_requests = Some(boolean_value(
                    value,
                    &format!("{} stacking_requests", api.context()),
                )?);
                Ok(())
            }
            "opacity" if api.accepts_appearance() => {
                appearance_property = true;
                opacity = crate::appearance::lua::parse_opacity_states(
                    value,
                    &format!("{} opacity", api.context()),
                )?;
                Ok(())
            }
            "dim_inactive" if api.accepts_appearance() => {
                appearance_property = true;
                dim_inactive = Some(crate::appearance::lua::parse_dim(
                    value,
                    &format!("{} dim_inactive", api.context()),
                )?);
                Ok(())
            }
            "dim_around" if api.accepts_appearance() => {
                appearance_property = true;
                dim_around = Some(crate::appearance::lua::parse_dim_around(
                    value,
                    &format!("{} dim_around", api.context()),
                )?);
                Ok(())
            }
            "border" if api.accepts_appearance() => {
                appearance_property = true;
                border = crate::border::lua::parse_override(
                    value,
                    &format!("{} border", api.context()),
                )?;
                Ok(())
            }
            "blur" if api.accepts_appearance() => {
                appearance_property = true;
                blur = Some(boolean_value(value, &format!("{} blur", api.context()))?);
                Ok(())
            }
            "shadow" if api.accepts_appearance() => {
                appearance_property = true;
                shadow = Some(boolean_value(value, &format!("{} shadow", api.context()))?);
                Ok(())
            }
            "blur_mode" if api.accepts_appearance() => {
                appearance_property = true;
                let value = string_value(value, &format!("{} blur_mode", api.context()))?;
                blur_mode = Some(BlurMode::parse(&value).ok_or_else(|| {
                    schema_error(format!(
                        "{} blur_mode must be optimized or scene",
                        api.context()
                    ))
                })?);
                Ok(())
            }
            "idle_inhibit" if api.accepts_appearance() => {
                appearance_property = true;
                let value = string_value(value, &format!("{} idle_inhibit", api.context()))?;
                idle_inhibit = Some(IdleInhibitMode::parse(&value).ok_or_else(|| {
                    schema_error(format!(
                        "{} idle_inhibit must be none, always, focus, or fullscreen",
                        api.context()
                    ))
                })?);
                Ok(())
            }
            "render_unfocused" if api.accepts_appearance() => {
                appearance_property = true;
                render_unfocused = Some(boolean_value(
                    value,
                    &format!("{} render_unfocused", api.context()),
                )?);
                Ok(())
            }
            "block_out_style" if api.accepts_appearance() => {
                appearance_property = true;
                block_out.style = Some(crate::appearance::lua::parse_block_out_style(
                    value,
                    &format!("{} block_out_style", api.context()),
                )?);
                Ok(())
            }
            "block_out_from" if api.accepts_appearance() => {
                appearance_property = true;
                block_out.from = Some(crate::appearance::lua::parse_block_out_from(
                    value,
                    &format!("{} block_out_from", api.context()),
                )?);
                Ok(())
            }
            "popups" if api.accepts_appearance() => {
                appearance_property = true;
                popup_policy =
                    crate::appearance::lua::parse_popup_policy(value, "window rule popups")?;
                Ok(())
            }
            _ => Err(schema_error(format!(
                "unknown {} field `{key}`",
                api.context()
            ))),
        }
    })?;

    if matches!(api, RuleApi::Canonical)
        && !opening_property
        && !appearance_property
        && tearing.is_none()
    {
        return Err(schema_error(
            "sweets.window_rule requires at least one opening, appearance or presentation property",
        ));
    }
    if matches!(api, RuleApi::AppearanceAdapter) && !appearance_property {
        return Err(schema_error(
            "sweets.appearance_rule requires at least one appearance property",
        ));
    }

    let matcher = matcher.finish(api.context())?;
    if special.is_some() && (workspace.is_some() || !monitors.is_empty()) {
        return Err(schema_error(
            "window rule special cannot be combined with workspace or monitor",
        ));
    }
    let opening_policy = OpeningPolicy {
        workspace,
        monitors: monitors.into(),
        special,
        floating,
        group,
        pinned,
        focus,
        focus_on_hover,
        decorations,
        size,
        min_size,
        max_size,
        position,
        maximized,
        fullscreen,
        adaptive_sync,
        stacking,
        corner_radius,
        on_activate,
        column_width,
        scroll_factor,
        touchpad_scroll_factor,
        pinch_factor,
        keep_aspect_ratio,
        remember_geometry,
        close_protection_ms,
        animation,
        shortcuts_inhibit,
        maximize_requests,
        minimize_requests,
        fullscreen_requests,
        stacking_requests,
    }
    .validated()
    .map_err(|error| schema_error(error.to_string()))?;
    if let Some(conflict) = opening_policy.pinned_conflict() {
        return Err(schema_error(format!(
            "{} pin requires an ordinary floating window, not {conflict}",
            api.context()
        )));
    }
    if opening_policy.size_bounds_conflict() {
        return Err(schema_error(format!(
            "{} min_size must not exceed its max_size",
            api.context()
        )));
    }
    let appearance_policy = AppearancePolicy::new(
        opacity,
        dim_inactive,
        border,
        blur,
        blur_mode,
        shadow,
        idle_inhibit,
        render_unfocused,
        block_out,
    )
    .with_dim_around(dim_around);
    debug_assert_eq!(
        appearance_property,
        !appearance_policy.is_empty() || !popup_policy.is_empty()
    );
    Ok(WindowRule::new(
        matcher,
        opening_policy,
        appearance_policy,
        popup_policy,
        tearing,
    ))
}

fn parse_backend(value: Value, context: &str) -> mlua::Result<ViewBackend> {
    let value = string_value(value, &format!("{context} backend"))?;
    match value.as_str() {
        "xdg" => Ok(ViewBackend::Xdg),
        "xwayland" => Ok(ViewBackend::XWayland),
        _ => Err(schema_error(format!(
            "{context} backend must be xdg or xwayland"
        ))),
    }
}

pub(crate) fn parse_window_matcher(value: Value) -> mlua::Result<RuleMatcher> {
    parse_live_window_matcher(value, "focus_window matcher")
}

pub(crate) fn parse_live_window_matcher(value: Value, context: &str) -> mlua::Result<RuleMatcher> {
    let table = table_value(value, context)?;
    let mut builder = MatcherBuilder::default();
    for_each_field(table, context, |key, value| {
        if builder.parse_field(&key, &value, context)? {
            Ok(())
        } else {
            Err(schema_error(format!("unknown {context} field `{key}`")))
        }
    })?;
    let matcher = builder.finish(context)?;
    for clause in std::iter::once(matcher.require()).chain(matcher.exclude()) {
        if clause.dialog().is_some()
            || clause.transient().is_some()
            || clause.at_startup().is_some()
        {
            return Err(schema_error(format!(
                "{context} does not accept dialog, transient, or at_startup, including in exclude"
            )));
        }
    }
    if matcher.owned_bytes() > super::WINDOW_RULE_AGGREGATE_BYTES {
        return Err(schema_error(format!(
            "{context} exceeds the window-rule byte limit"
        )));
    }
    Ok(matcher)
}

#[derive(Default)]
pub(crate) struct MatcherBuilder {
    require: RulePredicates,
    exclude: Vec<RulePredicates>,
}

impl MatcherBuilder {
    pub(crate) fn parse_field(
        &mut self,
        key: &str,
        value: &Value,
        context: &str,
    ) -> mlua::Result<bool> {
        if key == "exclude" {
            self.exclude = parse_exclusions(value.clone(), context)?;
            return Ok(true);
        }
        parse_predicate(&mut self.require, key, value, context)
    }

    pub(crate) fn finish(self, context: &str) -> mlua::Result<RuleMatcher> {
        RuleMatcher::new(self.require, self.exclude)
            .map_err(|error| schema_error(format!("{context} {error}")))
    }
}

/// parses one predicate into target, answering whether key named one
fn parse_predicate(
    target: &mut RulePredicates,
    key: &str,
    value: &Value,
    context: &str,
) -> mlua::Result<bool> {
    match key {
        "backend" => target.backend = Some(parse_backend(value.clone(), context)?),
        "app_id" => {
            target.app_id = Some(string_match_value(
                value.clone(),
                &format!("{context} app_id"),
            )?)
        }
        "instance" => {
            target.instance = Some(string_match_value(
                value.clone(),
                &format!("{context} instance"),
            )?);
        }
        "sandbox_engine" => {
            target.sandbox_engine = Some(string_match_value(
                value.clone(),
                &format!("{context} sandbox_engine"),
            )?);
        }
        "sandbox_app_id" => {
            target.sandbox_app_id = Some(string_match_value(
                value.clone(),
                &format!("{context} sandbox_app_id"),
            )?);
        }
        "title" => {
            target.title = Some(string_match_value(
                value.clone(),
                &format!("{context} title"),
            )?)
        }
        "dialog" => {
            target.dialog = Some(boolean_value(value.clone(), &format!("{context} dialog"))?)
        }
        "transient" => {
            target.transient = Some(boolean_value(
                value.clone(),
                &format!("{context} transient"),
            )?)
        }
        "at_startup" => {
            target.at_startup = Some(boolean_value(
                value.clone(),
                &format!("{context} at_startup"),
            )?)
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn parse_exclusions(value: Value, context: &str) -> mlua::Result<Vec<RulePredicates>> {
    parse_clauses(value, &format!("{context} exclude"), |table, context| {
        let mut clause = RulePredicates::default();
        for_each_field(table, context, |key, value| {
            if parse_predicate(&mut clause, &key, &value, context)? {
                return Ok(());
            }
            Err(schema_error(format!("unknown {context} field `{key}`")))
        })?;
        if clause.is_empty() {
            return Err(schema_error(format!(
                "{context} requires at least one matcher"
            )));
        }
        Ok(clause)
    })
}

/// parses one clause table or a list of them
pub(crate) fn parse_clauses<T>(
    value: Value,
    context: &str,
    mut parse: impl FnMut(Table, &str) -> mlua::Result<T>,
) -> mlua::Result<Vec<T>> {
    let table = table_value(value, context)?;
    let length = table.raw_len();
    if length == 0 {
        return Ok(vec![parse(table, context)?]);
    }
    let mut clauses = Vec::with_capacity(length);
    for index in 1..=length {
        let clause = table_value(table.raw_get::<Value>(index)?, context)?;
        clauses.push(parse(clause, context)?);
    }
    if clauses.len() != table_field_count(&table)? {
        return Err(schema_error(format!(
            "{context} must be one clause or a list of clauses, not both"
        )));
    }
    Ok(clauses)
}

fn table_field_count(table: &Table) -> mlua::Result<usize> {
    let mut fields = 0;
    table.for_each::<Value, Value>(|_, _| {
        fields += 1;
        Ok(())
    })?;
    Ok(fields)
}

pub(crate) fn parse_size(value: Value, context: &str) -> mlua::Result<RuleSize> {
    let table = table_value(value, context)?;
    validate_pair_shape(&table, context, "values")?;
    Ok(RuleSize::new(
        parse_length(table.raw_get::<Value>(1)?, &format!("{context} width"))?,
        parse_length(table.raw_get::<Value>(2)?, &format!("{context} height"))?,
    ))
}

pub(crate) fn parse_position(value: Value, context: &str) -> mlua::Result<RulePosition> {
    match value {
        Value::String(value) => {
            let value = string_value(Value::String(value), context)?;
            if value == "pointer" {
                return Ok(RulePosition::Pointer);
            }
            Ok(RulePosition::Anchor(parse_anchor(&value, context)?))
        }
        Value::Table(table) if table.raw_len() == 0 => {
            let mut count = 0;
            table.for_each::<Value, Value>(|key, _| {
                count += 1;
                let name = string_value(key, &format!("{context} key"))?;
                if !matches!(name.as_str(), "anchor" | "x" | "y") {
                    return Err(schema_error(format!("unknown {context} field `{name}`")));
                }
                Ok(())
            })?;
            if count != 3 {
                return Err(schema_error(format!("{context} requires anchor, x, and y")));
            }
            let anchor = string_value(
                table.raw_get::<Value>("anchor")?,
                &format!("{context} anchor"),
            )?;
            let x = parse_offset(table.raw_get::<Value>("x")?, &format!("{context} x"))?;
            let y = parse_offset(table.raw_get::<Value>("y")?, &format!("{context} y"))?;
            Ok(RulePosition::AnchoredOffset(
                parse_anchor(&anchor, context)?,
                x,
                y,
            ))
        }
        Value::Table(table) => {
            validate_pair_shape(&table, context, "values")?;
            Ok(RulePosition::Coordinates(
                parse_length(table.raw_get::<Value>(1)?, &format!("{context} x"))?,
                parse_length(table.raw_get::<Value>(2)?, &format!("{context} y"))?,
            ))
        }
        value => Err(schema_error(format!(
            "{context} must be an anchor, pointer, pair, or anchored offset, got {}",
            value.type_name()
        ))),
    }
}

fn parse_anchor(value: &str, context: &str) -> mlua::Result<WindowAnchor> {
    match value {
        "center" => Ok(WindowAnchor::Center),
        "top-left" => Ok(WindowAnchor::TopLeft),
        "top" => Ok(WindowAnchor::Top),
        "top-right" => Ok(WindowAnchor::TopRight),
        "left" => Ok(WindowAnchor::Left),
        "right" => Ok(WindowAnchor::Right),
        "bottom-left" => Ok(WindowAnchor::BottomLeft),
        "bottom" => Ok(WindowAnchor::Bottom),
        "bottom-right" => Ok(WindowAnchor::BottomRight),
        _ => Err(schema_error(format!("unknown {context} `{value}`"))),
    }
}

fn parse_offset(value: Value, field: &str) -> mlua::Result<RuleLength> {
    let number = match value {
        Value::Integer(value) => value as f64,
        Value::Number(value) => value,
        value => {
            return Err(schema_error(format!(
                "{field} must be a number, got {}",
                value.type_name()
            )));
        }
    };
    RuleLength::offset(number)
        .ok_or_else(|| schema_error(format!("{field} must be finite and 0 through 16384")))
}

pub(crate) fn parse_length(value: Value, field: &str) -> mlua::Result<RuleLength> {
    let number = match value {
        Value::Integer(value) => value as f64,
        Value::Number(value) => value,
        value => {
            return Err(schema_error(format!(
                "{field} must be a number, got {}",
                value.type_name()
            )));
        }
    };
    RuleLength::new(number).ok_or_else(|| {
        schema_error(format!(
            "{field} must be finite and greater than 0 through 16384"
        ))
    })
}

fn parse_stacking(value: Value) -> mlua::Result<WindowStacking> {
    let value = string_value(value, "window rule stacking")?;
    match value.as_str() {
        "normal" => Ok(WindowStacking::Normal),
        "above" => Ok(WindowStacking::Above),
        "below" => Ok(WindowStacking::Below),
        _ => Err(schema_error(
            "window rule stacking must be normal, above, or below",
        )),
    }
}

pub(crate) fn table_value(value: Value, field: &str) -> mlua::Result<Table> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{field} must be a table, got {}",
            value.type_name()
        )));
    };
    Ok(table)
}

/// checks for exactly two consecutive entries, called `entries` in the message
pub(crate) fn validate_pair_shape(table: &Table, field: &str, entries: &str) -> mlua::Result<()> {
    if table.raw_len() != 2 {
        return Err(schema_error(format!(
            "{field} must contain exactly two {entries}"
        )));
    }
    let mut fields = 0;
    table.for_each::<Value, Value>(|key, _| {
        fields += 1;
        let Value::Integer(index) = key else {
            return Err(schema_error(format!(
                "{field} keys must be consecutive integers"
            )));
        };
        if !(1..=2).contains(&index) {
            return Err(schema_error(format!(
                "{field} keys must be consecutive integers"
            )));
        }
        Ok(())
    })?;
    if fields != 2 {
        return Err(schema_error(format!("{field} must not contain holes")));
    }
    Ok(())
}
