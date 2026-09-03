use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table, Value};

use crate::{
    AnimationDuration, AnimationSpec, LayerSlideDistance, LayerSlideOrigin,
    WindowAnimationDirection, WindowAnimationDistance, WindowAnimationScale, WindowAnimationType,
    WorkspaceAnimationDirection,
    animation::curve::{CurveRegistry, lua::curve_value},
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
            parse(table, &mut candidate.config, &candidate.curves)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config, curves: &CurveRegistry) -> mlua::Result<()> {
    let mut next = config.animations();
    // Lua does not order a table's fields, so `defaults` is read before the
    // sections rather than when the iteration happens to reach it. That is
    // also what makes a section win over it
    seed_defaults(&table, &mut next, curves)?;
    for_each_field(table, "animations", |key, value| match key.as_str() {
        "enabled" => {
            next.set_enabled(boolean_value(value, "animations.enabled")?);
            Ok(())
        }
        // Already applied above; reaching it here keeps it a known field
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
        "window_open" => parse_window_effect(
            table_value(value, "animations.window_open")?,
            "animations.window_open",
            next.window_open_mut(),
            curves,
        ),
        "window_close" => parse_window_effect(
            table_value(value, "animations.window_close")?,
            "animations.window_close",
            next.window_close_mut(),
            curves,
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
        "workspace_switch" => parse_workspace(
            table_value(value, "animations.workspace_switch")?,
            next.workspace_switch_mut(),
            curves,
        ),
        _ => Err(schema_error(format!("unknown animations field `{key}`"))),
    })?;
    *config.animations_mut() = next;
    Ok(())
}

/// Apply `animations.defaults` to every family before the sections parse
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

/// Which whole-object visuals one section accepts.
///
/// A window is composited from a renderer-owned image, so it can be scaled. A
/// layer surface is drawn from its live surface tree, which the scene can
/// translate and blend but not scale, so `zoom` is rejected at the boundary
/// rather than silently ignored at render time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EffectSet {
    Whole,
    Translatable,
}

impl EffectSet {
    fn parse(self, value: &str) -> Option<WindowAnimationType> {
        let effect = WindowAnimationType::parse(value)?;
        match (self, effect) {
            (Self::Translatable, WindowAnimationType::Zoom) => None,
            _ => Some(effect),
        }
    }

    const fn accepted(self) -> &'static str {
        match self {
            Self::Whole => "fade, zoom, or slide",
            Self::Translatable => "fade, slide, or slide_fade",
        }
    }

    /// Whether this section has a `scale` to tune.
    ///
    /// `scale` exists only for `zoom`, so a section that cannot zoom rejects
    /// it rather than validating a value nothing will ever read.
    const fn scales(self) -> bool {
        matches!(self, Self::Whole)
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

/// A layer section's `type`, which also decides whether a slide fades
fn parse_layer_type(value: &str) -> Option<(WindowAnimationType, bool)> {
    match value {
        "slide_fade" => Some((WindowAnimationType::Slide, true)),
        other => EffectSet::Translatable
            .parse(other)
            .map(|effect| (effect, false)),
    }
}

/// A layer section, whose `type` may also be `slide_fade` and whose
/// `direction` may also be `auto`
fn parse_layer_effect(
    table: Table,
    section: &str,
    spec: &mut crate::LayerAnimationSpec,
    curves: &CurveRegistry,
) -> mlua::Result<()> {
    for_each_field(table, section, |key, value| match key.as_str() {
        "type" => {
            let value = string_value(value, &format!("{section}.type"))?;
            let (effect, slide_fades) = parse_layer_type(&value).ok_or_else(|| {
                schema_error(format!(
                    "{section}.type must be {}",
                    EffectSet::Translatable.accepted()
                ))
            })?;
            spec.visual_mut().set_effect(effect);
            spec.set_slide_fades(slide_fades);
            Ok(())
        }
        "direction" => {
            let value = string_value(value, &format!("{section}.direction"))?;
            let origin = LayerSlideOrigin::parse(&value).ok_or_else(|| {
                schema_error(format!(
                    "{section}.direction must be auto, left, right, up, or down"
                ))
            })?;
            spec.set_origin(origin);
            Ok(())
        }
        "distance" => {
            spec.set_distance(parse_layer_distance(value, &format!("{section}.distance"))?);
            Ok(())
        }
        _ => parse_effect_field(
            &key,
            value,
            section,
            EffectSet::Translatable,
            spec.visual_mut(),
            curves,
        ),
    })
}

/// A layer section's `distance`, which is `"auto"` or a number of pixels.
///
/// A window section takes only the number: it is placed by a layout and has no
/// edge of its own to clear, so there is nothing for `"auto"` to measure there.
pub(crate) fn parse_layer_distance(value: Value, field: &str) -> mlua::Result<LayerSlideDistance> {
    if matches!(value, Value::String(_)) {
        let text = string_value(value, field)?;
        return if text == "auto" {
            Ok(LayerSlideDistance::Edge)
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
    Ok(LayerSlideDistance::Fixed(distance))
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

/// One field shared by every whole-object section.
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
            let effect = effects.parse(&value).ok_or_else(|| {
                schema_error(format!("{section}.type must be {}", effects.accepted()))
            })?;
            spec.set_effect(effect);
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
            let direction = WindowAnimationDirection::parse(&value).ok_or_else(|| {
                schema_error(format!(
                    "{section}.direction must be left, right, up, or down"
                ))
            })?;
            spec.set_direction(direction);
            Ok(())
        }
        "distance" if matches!(&value, Value::String(text) if text.as_bytes() == "auto") => {
            Err(schema_error(format!(
                "{section}.distance must be a number; auto is accepted only by \
                 layer_open and layer_close"
            )))
        }
        "distance" => {
            let value = integer_value(
                value,
                &format!("{section}.distance"),
                i32::from(WindowAnimationDistance::MIN),
                i32::from(WindowAnimationDistance::MAX),
            )?;
            let distance = WindowAnimationDistance::new(value as u16)
                .unwrap_or_else(|| unreachable!("integer bounds were validated"));
            spec.set_distance(distance);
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
