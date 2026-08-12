use mlua::Value;

use crate::{
    PopupAppearancePolicy, ViewOpacity,
    lua::{for_each_field, number_value, schema_error},
    rule_lua::table_value,
};

pub(crate) fn parse_popup_policy(
    value: Value,
    context: &str,
) -> mlua::Result<PopupAppearancePolicy> {
    let table = table_value(value, context)?;
    let mut opacity = None;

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
        _ => Err(schema_error(format!("unknown {context} field `{key}`"))),
    })?;

    let policy = PopupAppearancePolicy::new(opacity);
    if policy.is_empty() {
        return Err(schema_error(format!(
            "{context} requires at least one appearance property"
        )));
    }
    Ok(policy)
}
