use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    ANIMATION_SHADER_MAX_BYTES, AnimationDuration, AnimationShader, AnimationSpec, SlideDistance,
    SlideOrigin, WindowAnimationDistance, WindowAnimationScale, WindowAnimationType,
    WorkspaceAnimationDirection,
    animation::curve::{CurveRegistry, lua::curve_value},
    animation::{
        WindowAnimationFamily, WindowAnimationFamilyRule, WindowAnimationPatch, WindowAnimationRule,
    },
    include::SourceLoader,
    lua::{
        Candidate, boolean_value, for_each_field, integer_value, number_value, schema_error,
        string_value,
    },
};

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    crate::animation::curve::lua::install(lua, sweets, Rc::clone(&candidate))?;
    sweets.set(
        "animations",
        lua.create_function(move |_, table: Table| {
            let candidate = &mut *candidate.borrow_mut();
            if candidate.animations_seen {
                return Err(schema_error("sweets.animations may be declared only once"));
            }
            candidate.animations_seen = true;
            let sources = candidate.sources.clone();
            parse(
                table,
                &mut candidate.config,
                &candidate.curves,
                sources.as_ref(),
            )
        })?,
    )
}

fn parse(
    table: Table,
    config: &mut crate::Config,
    curves: &CurveRegistry,
    sources: Option<&Rc<RefCell<SourceLoader>>>,
) -> mlua::Result<()> {
    let mut next = config.animations();
    let mut shaders = config.animation_shaders().clone();
    // lua does not order a table's fields, so `defaults` is read before the
    // sections rather than when the iteration happens to reach it. That is
    // also what makes a section win over it
    seed_defaults(&table, &mut next, curves)?;
    for_each_field(table, "animations", |key, value| match key.as_str() {
        "enabled" => {
            next.set_enabled(boolean_value(value, "animations.enabled")?);
            Ok(())
        }
        // already applied above. reaching it here keeps it a known field
        "defaults" => Ok(()),
        "window_move" => parse_common(
            table_value(value, "animations.window_move")?,
            "animations.window_move",
            next.window_move_mut(),
            curves,
        ),
        "border" => parse_common(
            table_value(value, "animations.border")?,
            "animations.border",
            next.border_mut(),
            curves,
        ),
        "window_opacity" => parse_common(
            table_value(value, "animations.window_opacity")?,
            "animations.window_opacity",
            next.window_opacity_mut(),
            curves,
        ),
        "window_open" => parse_shaded_window(
            table_value(value, "animations.window_open")?,
            "animations.window_open",
            next.window_open_mut(),
            shaders.window_open_mut(),
            curves,
            sources,
        ),
        "window_close" => parse_shaded_window(
            table_value(value, "animations.window_close")?,
            "animations.window_close",
            next.window_close_mut(),
            shaders.window_close_mut(),
            curves,
            sources,
        ),
        "window_minimize" => parse_window_effect(
            table_value(value, "animations.window_minimize")?,
            "animations.window_minimize",
            next.window_minimize_mut(),
            curves,
        ),
        "layer_open" => parse_layer_effect(
            table_value(value, "animations.layer_open")?,
            "animations.layer_open",
            next.layer_open_mut(),
            curves,
        ),
        "layer_close" => parse_layer_effect(
            table_value(value, "animations.layer_close")?,
            "animations.layer_close",
            next.layer_close_mut(),
            curves,
        ),
        "special_workspace" => parse_window_effect(
            table_value(value, "animations.special_workspace")?,
            "animations.special_workspace",
            next.special_workspace_mut().visual_mut(),
            curves,
        ),
        "overview" => parse_common(
            table_value(value, "animations.overview")?,
            "animations.overview",
            next.overview_mut(),
            curves,
        ),
        "overlay" => parse_common(
            table_value(value, "animations.overlay")?,
            "animations.overlay",
            next.overlay_mut(),
            curves,
        ),
        "workspace_switch" => parse_workspace(
            table_value(value, "animations.workspace_switch")?,
            next.workspace_switch_mut(),
            curves,
        ),
        _ => Err(schema_error(format!("unknown animations field `{key}`"))),
    })?;
    *config.animations_mut() = next;
    *config.animation_shaders_mut() = shaders;
    Ok(())
}

/// apply animations.defaults to every family before the sections parse
fn seed_defaults(
    table: &Table,
    next: &mut crate::AnimationsConfig,
    curves: &CurveRegistry,
) -> mlua::Result<()> {
    let Some(defaults) = table.get::<Option<Value>>("defaults")? else {
        return Ok(());
    };
    let defaults = table_value(defaults, "animations.defaults")?;
    let mut duration = None;
    let mut curve = None;
    for_each_field(defaults, "animations.defaults", |key, value| {
        match key.as_str() {
            "duration" => duration = Some(duration_value(value, "animations.defaults")?),
            "curve" => curve = Some(curve_value(value, "animations.defaults.curve", curves)?),
            "enabled" => {
                return Err(schema_error(
                    "animations.defaults has no enabled: use animations.enabled for the \
                     master switch, or the family's own enabled",
                ));
            }
            _ => {
                return Err(schema_error(format!(
                    "unknown animations.defaults field `{key}`; it accepts duration and curve"
                )));
            }
        }
        Ok(())
    })?;
    next.apply_defaults(duration, curve);
    Ok(())
}

/// which whole-object visuals one section accepts
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EffectSet {
    Whole,
    /// `Whole` plus a user shader
    Shaded,
    Translatable,
}

impl EffectSet {
    /// one section's `type`, which also decides whether a slide fades
    fn parse(self, value: &str) -> Option<(WindowAnimationType, bool)> {
        if value == "slide_fade" {
            return Some((WindowAnimationType::Slide, true));
        }
        let effect = WindowAnimationType::parse(value)?;
        match (self, effect) {
            (Self::Translatable, WindowAnimationType::Zoom)
            | (Self::Whole | Self::Translatable, WindowAnimationType::Shader) => None,
            _ => Some((effect, false)),
        }
    }

    const fn accepted(self) -> &'static str {
        match self {
            Self::Whole => "fade, zoom, slide, or slide_fade",
            Self::Shaded => "fade, zoom, slide, slide_fade, or shader",
            Self::Translatable => "fade, slide, or slide_fade",
        }
    }

    const fn scales(self) -> bool {
        matches!(self, Self::Whole | Self::Shaded)
    }
}

fn parse_window_effect(
    table: Table,
    section: &str,
    spec: &mut crate::WindowAnimationSpec,
    curves: &CurveRegistry,
) -> mlua::Result<()> {
    parse_effect(table, section, EffectSet::Whole, spec, curves)
}

/// `window_open` or `window_close`, the sections that may name a shader file
fn parse_shaded_window(
    table: Table,
    section: &str,
    spec: &mut crate::WindowAnimationSpec,
    slot: &mut Option<AnimationShader>,
    curves: &CurveRegistry,
    sources: Option<&Rc<RefCell<SourceLoader>>>,
) -> mlua::Result<()> {
    let mut shader_path = None;
    let mut type_set = false;
    for_each_field(table, section, |key, value| {
        match key.as_str() {
            "shader" => {
                shader_path = Some(string_value(value, &format!("{section}.shader"))?);
                return Ok(());
            }
            "type" => type_set = true,
            _ => {}
        }
        parse_effect_field(&key, value, section, EffectSet::Shaded, spec, curves)
    })?;
    let shaded = spec.effect() == WindowAnimationType::Shader;
    if type_set && !shaded {
        *slot = None;
    }
    if let Some(path) = shader_path {
        if !shaded {
            return Err(schema_error(format!(
                "{section}.shader requires type = \"shader\""
            )));
        }
        let sources = sources.ok_or_else(|| {
            schema_error(format!(
                "{section}.shader requires a configuration loaded from a file"
            ))
        })?;
        let file = sources
            .borrow_mut()
            .read_asset(&path, ANIMATION_SHADER_MAX_BYTES)
            .map_err(schema_error)?;
        let shader =
            AnimationShader::from_file(file.canonical, file.bytes).map_err(schema_error)?;
        *slot = Some(shader);
    }
    if shaded && slot.is_none() {
        return Err(schema_error(format!(
            "{section}.type = \"shader\" requires shader, a GLSL file path"
        )));
    }
    Ok(())
}

pub(crate) fn parse_window_rule_animation(
    value: Value,
    curves: &CurveRegistry,
) -> mlua::Result<WindowAnimationRule> {
    let Value::Table(table) = value else {
        return Ok(WindowAnimationRule::from_enabled(boolean_value(
            value,
            "window rule animation",
        )?));
    };
    let mut rule = WindowAnimationRule::default();
    for_each_field(table, "window rule animation", |key, value| {
        let family = match key.as_str() {
            "open" => WindowAnimationFamily::Open,
            "close" => WindowAnimationFamily::Close,
            "minimize" => WindowAnimationFamily::Minimize,
            _ => {
                return Err(schema_error(format!(
                    "unknown window rule animation field `{key}`"
                )));
            }
        };
        let section = format!("window rule animation.{key}");
        let family_rule = parse_rule_effect(value, &section, EffectSet::Whole, curves)?;
        rule.set_family(family, family_rule);
        Ok(())
    })?;
    if rule.is_empty() {
        return Err(schema_error(
            "window rule animation requires open, close, or minimize",
        ));
    }
    Ok(rule)
}

pub(crate) fn parse_layer_rule_effect(
    value: Value,
    section: &str,
    curves: &CurveRegistry,
) -> mlua::Result<WindowAnimationFamilyRule> {
    parse_rule_effect(value, section, EffectSet::Translatable, curves)
}

fn parse_rule_effect(
    value: Value,
    section: &str,
    effects: EffectSet,
    curves: &CurveRegistry,
) -> mlua::Result<WindowAnimationFamilyRule> {
    let Value::Table(fields) = value else {
        if !boolean_value(value, section)? {
            return Ok(WindowAnimationFamilyRule::Disabled);
        }
        return Err(schema_error(format!(
            "{section} must be false or a style table"
        )));
    };
    let mut patch = WindowAnimationPatch::default();
    let mut spec = crate::WindowAnimationSpec::default();
    for_each_field(fields, section, |field, value| {
        if field == "enabled" {
            return Err(schema_error(format!("unknown {section} field `enabled`")));
        }
        parse_effect_field(&field, value, section, effects, &mut spec, curves)?;
        match field.as_str() {
            "type" => patch.effect = Some((spec.effect(), spec.slide_fades())),
            "scale" => patch.scale = Some(spec.scale()),
            "direction" => patch.origin = Some(spec.origin()),
            "distance" => patch.distance = Some(spec.distance()),
            "duration" => patch.duration = Some(spec.duration()),
            "curve" => patch.curve = Some(spec.curve()),
            _ => unreachable!("parse_effect_field validated the key"),
        }
        Ok(())
    })?;
    if patch.is_empty() {
        return Err(schema_error(format!(
            "{section} requires at least one style field"
        )));
    }
    Ok(WindowAnimationFamilyRule::Style(patch))
}

/// layer section, which differs from a window section only in refusing
/// `zoom`
fn parse_layer_effect(
    table: Table,
    section: &str,
    spec: &mut crate::LayerAnimationSpec,
    curves: &CurveRegistry,
) -> mlua::Result<()> {
    for_each_field(table, section, |key, value| {
        parse_effect_field(
            &key,
            value,
            section,
            EffectSet::Translatable,
            spec.visual_mut(),
            curves,
        )
    })
}

/// sections distance, which is "auto" or a number of pixels
pub(crate) fn parse_slide_distance(value: Value, field: &str) -> mlua::Result<SlideDistance> {
    if matches!(value, Value::String(_)) {
        let text = string_value(value, field)?;
        return if text == "auto" {
            Ok(SlideDistance::Edge)
        } else {
            Err(distance_error(field))
        };
    }
    let pixels = integer_value(
        value,
        field,
        i32::from(WindowAnimationDistance::MIN),
        i32::from(WindowAnimationDistance::MAX),
    )
    .map_err(|_| distance_error(field))?;
    let distance = WindowAnimationDistance::new(pixels as u16)
        .unwrap_or_else(|| unreachable!("integer bounds were validated"));
    Ok(SlideDistance::Fixed(distance))
}

fn distance_error(field: &str) -> mlua::Error {
    schema_error(format!(
        "{field} must be auto or a whole number of pixels between {} and {}",
        WindowAnimationDistance::MIN,
        WindowAnimationDistance::MAX
    ))
}

fn parse_effect(
    table: Table,
    section: &str,
    effects: EffectSet,
    spec: &mut crate::WindowAnimationSpec,
    curves: &CurveRegistry,
) -> mlua::Result<()> {
    for_each_field(table, section, |key, value| {
        parse_effect_field(&key, value, section, effects, spec, curves)
    })
}

/// one field shared by every whole-object section
fn parse_effect_field(
    key: &str,
    value: Value,
    section: &str,
    effects: EffectSet,
    spec: &mut crate::WindowAnimationSpec,
    curves: &CurveRegistry,
) -> mlua::Result<()> {
    match key {
        "enabled" | "duration" | "curve" => {
            parse_common_field(key, value, section, spec.animation_mut(), curves)
        }
        "type" => {
            let value = string_value(value, &format!("{section}.type"))?;
            if value == "shader" && effects != EffectSet::Shaded {
                return Err(schema_error(format!(
                    "{section}.type cannot be shader; only animations.window_open and animations.window_close take a shader"
                )));
            }
            let (effect, slide_fades) = effects.parse(&value).ok_or_else(|| {
                schema_error(format!("{section}.type must be {}", effects.accepted()))
            })?;
            spec.set_effect(effect);
            spec.set_slide_fades(slide_fades);
            Ok(())
        }
        "scale" if !effects.scales() => Err(schema_error(format!(
            "{section} has no scale: it accepts {}",
            effects.accepted()
        ))),
        "scale" => {
            let value = number_value(value, &format!("{section}.scale"))?;
            let scale = WindowAnimationScale::new(value).ok_or_else(|| {
                schema_error(format!(
                    "{section}.scale must be finite and between {} and {}",
                    WindowAnimationScale::MIN,
                    WindowAnimationScale::MAX
                ))
            })?;
            spec.set_scale(scale);
            Ok(())
        }
        "direction" => {
            let value = string_value(value, &format!("{section}.direction"))?;
            let origin = SlideOrigin::parse(&value).ok_or_else(|| {
                schema_error(format!(
                    "{section}.direction must be auto, left, right, up, or down"
                ))
            })?;
            spec.set_origin(origin);
            Ok(())
        }
        "distance" => {
            spec.set_distance(parse_slide_distance(value, &format!("{section}.distance"))?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown {section} field `{key}`"))),
    }
}

fn parse_workspace(
    table: Table,
    spec: &mut crate::WorkspaceAnimationSpec,
    curves: &CurveRegistry,
) -> mlua::Result<()> {
    for_each_field(
        table,
        "animations.workspace_switch",
        |key, value| match key.as_str() {
            "enabled" | "duration" | "curve" => parse_common_field(
                &key,
                value,
                "animations.workspace_switch",
                spec.animation_mut(),
                curves,
            ),
            "direction" => {
                let value = string_value(value, "animations.workspace_switch.direction")?;
                let direction = WorkspaceAnimationDirection::parse(&value).ok_or_else(|| {
                    schema_error(
                        "animations.workspace_switch.direction must be auto, horizontal, or vertical",
                    )
                })?;
                spec.set_direction(direction);
                Ok(())
            }
            _ => Err(schema_error(format!(
                "unknown animations.workspace_switch field `{key}`"
            ))),
        },
    )
}

fn parse_common(
    table: Table,
    section: &str,
    spec: &mut AnimationSpec,
    curves: &CurveRegistry,
) -> mlua::Result<()> {
    for_each_field(table, section, |key, value| {
        parse_common_field(&key, value, section, spec, curves)
    })
}

fn parse_common_field(
    key: &str,
    value: Value,
    section: &str,
    spec: &mut AnimationSpec,
    curves: &CurveRegistry,
) -> mlua::Result<()> {
    match key {
        "enabled" => {
            spec.set_enabled(boolean_value(value, &format!("{section}.enabled"))?);
            Ok(())
        }
        "duration" => {
            spec.set_duration(duration_value(value, section)?);
            Ok(())
        }
        "curve" => {
            spec.set_curve(curve_value(value, &format!("{section}.curve"), curves)?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown {section} field `{key}`"))),
    }
}

fn duration_value(value: Value, section: &str) -> mlua::Result<AnimationDuration> {
    let milliseconds = integer_value(
        value,
        &format!("{section}.duration"),
        i32::from(AnimationDuration::MIN_MS),
        i32::from(AnimationDuration::MAX_MS),
    )? as u16;
    AnimationDuration::new(milliseconds).ok_or_else(|| {
        schema_error(format!(
            "{section}.duration must be between 0 and {}",
            AnimationDuration::MAX_MS
        ))
    })
}

fn table_value(value: Value, field: &str) -> mlua::Result<Table> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "{field} must be a table, got {}",
            value.type_name()
        )));
    };
    Ok(table)
}
