use mlua::Value;

use super::BackgroundArtwork;
use crate::lua::{for_each_field, integer_value, schema_error, string_value};

pub(crate) fn parse(value: Value) -> mlua::Result<Option<BackgroundArtwork>> {
    if matches!(value, Value::Boolean(false)) {
        return Ok(None);
    }
    let Value::Table(table) = value else {
        return Err(schema_error(
            "general.background_artwork must be a table or false",
        ));
    };
    let mut artwork = BackgroundArtwork::default();
    for_each_field(table, "general.background_artwork", |key, value| {
        let field = format!("general.background_artwork.{key}");
        match key.as_str() {
            "source" => {
                let source = string_value(value, &field)?;
                if source.is_empty()
                    || source.len() > 4096
                    || source.chars().any(char::is_control)
                    || (source != "builtin:sweets" && !source.ends_with(".svg"))
                    || (source.starts_with('~') && !source.starts_with("~/"))
                    || source.contains("://")
                {
                    return Err(schema_error(format!(
                        "{field} must be builtin:sweets or a local .svg path"
                    )));
                }
                artwork.source = source;
            }
            "width" => artwork.width = integer_value(value, &field, 8, 1024)? as u16,
            "opacity" => artwork.opacity = integer_value(value, &field, 0, 100)? as u8,
            _ => return Err(schema_error(format!("unknown field {field}"))),
        }
        Ok(())
    })?;
    Ok(Some(artwork))
}
