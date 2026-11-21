use std::{cell::RefCell, rc::Rc};

use mlua::{Lua, Table};
use serde_json::{Value, json};

use crate::{
    Edges, GapsConfig,
    edges::edges_value,
    lua::{Candidate, boolean_value, for_each_field, integer_value, schema_error},
};

pub(crate) const TABLE: &str = "gaps";
const INNER: &str = "inner";
const OUTER: &str = "outer";
const SMART: &str = "smart";
const MANAGED_FIELDS: [&str; 3] = [INNER, OUTER, SMART];

#[derive(Clone, Copy)]
pub(crate) enum Fields {
    All,
    Managed,
}

pub(crate) fn schema() -> Value {
    let defaults = GapsConfig::default();
    let outer = defaults.outer();
    json!({
        "fields": {
            (INNER): { "default": defaults.inner(), "max": GapsConfig::MAX, "min": 0, "type": "integer" },
            (OUTER): {
                "default": {
                    "bottom": outer.bottom(),
                    "left": outer.left(),
                    "right": outer.right(),
                    "top": outer.top(),
                },
                "max": Edges::MAX,
                "min": 0,
                "type": "edges",
            },
            (SMART): { "default": defaults.smart(), "type": "boolean" },
        },
    })
}

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
    fields: Fields,
) -> mlua::Result<()> {
    sweets.set(
        TABLE,
        lua.create_function(move |_, table: Table| {
            let mut candidate = candidate.borrow_mut();
            if candidate.gaps_seen {
                return Err(schema_error("sweets.gaps may be declared only once"));
            }
            candidate.gaps_seen = true;
            parse(table, &mut candidate.config, fields)
        })?,
    )
}

fn parse(table: Table, config: &mut crate::Config, fields: Fields) -> mlua::Result<()> {
    for_each_field(table, TABLE, |key, value| {
        let key = key.as_str();
        if matches!(fields, Fields::Managed) && !MANAGED_FIELDS.contains(&key) {
            return Err(schema_error(format!(
                "gaps field `{key}` is unavailable in managed settings"
            )));
        }
        match key {
            INNER => {
                let gap = integer_value(value, "gaps.inner", 0, i32::from(GapsConfig::MAX))?;
                config.gaps_mut().set_inner(gap as u16);
            }
            OUTER => config
                .gaps_mut()
                .set_outer(edges_value(value, "gaps.outer")?),
            SMART => config
                .gaps_mut()
                .set_smart(boolean_value(value, "gaps.smart")?),
            _ => return Err(schema_error(format!("unknown gaps field `{key}`"))),
        }
        Ok(())
    })
}
