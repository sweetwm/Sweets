use mlua::Value;

use crate::{
    BlurMode, PopupAppearancePolicy, ViewOpacity,
    lua::{boolean_value, for_each_field, number_value, schema_error, string_value},
    rule::lua::table_value,
    window::lua::parse_corner_radius,
};

pub(crate) fn parse_popup_policy(
    value: Value,
    context: &str,
) -> mlua::Result<PopupAppearancePolicy> {
    let table = table_value(value, context)?;
    let mut opacity = None;
    let mut blur = None;
    let mut blur_mode = None;
    let mut corner_radius = None;

    for_each_field(table, context, |key, value| match key.as_str() {
        "opacity" => {
            let value = number_value(value, &format!("{context} opacity"))?;
            opacity = Some(ViewOpacity::new(value).ok_or_else(|| {
                schema_error(format!(
                    "{context} opacity must be finite and between 0.0 and 1.0"
                ))
            })?);
            Ok(())
        }
        "blur" => {
            blur = Some(boolean_value(value, &format!("{context} blur"))?);
            Ok(())
        }
        "blur_mode" => {
            let value = string_value(value, &format!("{context} blur_mode"))?;
            blur_mode = Some(BlurMode::parse(&value).ok_or_else(|| {
                schema_error(format!("{context} blur_mode must be optimized or scene"))
            })?);
            Ok(())
        }
        "corner_radius" => {
            corner_radius = Some(parse_corner_radius(
                value,
                &format!("{context}.corner_radius"),
            )?);
            Ok(())
        }
        _ => Err(schema_error(format!("unknown {context} field `{key}`"))),
    })?;

    let policy = PopupAppearancePolicy::new(opacity, blur, blur_mode, corner_radius);
    if policy.is_empty() {
        return Err(schema_error(format!(
            "{context} requires at least one appearance property"
        )));
    }
    Ok(policy)
}
