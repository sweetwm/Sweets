use std::{cell::RefCell, rc::Rc, sync::Arc};

use mlua::{Lua, Table, Value};

use super::{
    PERMISSION_RULE_LIMIT, PermissionMode, PermissionProtocol, PermissionRule, PermissionSet,
};
use crate::{
    lua::{Candidate, boolean_value, for_each_field, schema_error, string_value},
    string_match::string_match_value,
};

/// the sweets.permission rules, appended across configuration layers
#[derive(Default)]
pub(crate) struct PermissionRuleBuilder {
    rules: Vec<PermissionRule>,
}

impl PermissionRuleBuilder {
    fn push(&mut self, rule: PermissionRule) -> mlua::Result<()> {
        if self.rules.len() == PERMISSION_RULE_LIMIT {
            return Err(schema_error(format!(
                "sweets.permission may be declared at most {PERMISSION_RULE_LIMIT} times"
            )));
        }
        self.rules.push(rule);
        Ok(())
    }

    pub(crate) fn finish(self) -> Arc<[PermissionRule]> {
        self.rules.into()
    }
}

pub(crate) fn install(
    lua: &Lua,
    sweets: &Table,
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    let section = Rc::clone(&candidate);
    sweets.set(
        "permissions",
        lua.create_function(move |_, table: Table| {
            let mut candidate = section.borrow_mut();
            if candidate.permissions_seen {
                return Err(schema_error("sweets.permissions may be declared only once"));
            }
            candidate.permissions_seen = true;
            for_each_field(table, "permissions", |key, value| match key.as_str() {
                "enforce" => {
                    let enforce = boolean_value(value, "permissions.enforce")?;
                    candidate.config.permissions_mut().set_enforce(enforce);
                    Ok(())
                }
                _ => Err(schema_error(format!("unknown permissions field `{key}`"))),
            })
        })?,
    )?;

    sweets.set(
        "permission",
        lua.create_function(move |_, table: Table| {
            let rule = parse_rule(table)?;
            candidate.borrow_mut().permission_builder_mut().push(rule)
        })?,
    )
}

fn parse_rule(table: Table) -> mlua::Result<PermissionRule> {
    let mut program = None;
    let mut protocols = None;
    let mut mode = None;
    for_each_field(table, "permission", |key, value| match key.as_str() {
        "program" => {
            program = Some(string_match_value(value, "permission.program")?);
            Ok(())
        }
        "protocol" => {
            protocols = Some(protocols_value(value)?);
            Ok(())
        }
        "mode" => {
            let name = string_value(value, "permission.mode")?;
            mode = Some(
                PermissionMode::parse(&name)
                    .ok_or_else(|| schema_error("permission.mode must be allow or deny"))?,
            );
            Ok(())
        }
        _ => Err(schema_error(format!("unknown permission field `{key}`"))),
    })?;
    let program = program.ok_or_else(|| schema_error("permission requires `program`"))?;
    let protocols = protocols.ok_or_else(|| schema_error("permission requires `protocol`"))?;
    let mode = mode.ok_or_else(|| schema_error("permission requires `mode`"))?;
    Ok(PermissionRule::new(program, protocols, mode))
}

/// one protocol name, or a non-empty array of distinct names
fn protocols_value(value: Value) -> mlua::Result<PermissionSet> {
    let mut set = PermissionSet::NONE;
    match value {
        Value::String(_) => {
            set.insert(protocol_value(value)?);
        }
        Value::Table(table) => {
            table.for_each::<Value, Value>(|key, value| {
                let in_range = matches!(key, Value::Integer(index)
                    if (1..=PermissionProtocol::ALL.len() as i64).contains(&index));
                if !in_range {
                    return Err(schema_error(format!(
                        "permission.protocol must be a name or an array of at most {} names",
                        PermissionProtocol::ALL.len()
                    )));
                }
                let protocol = protocol_value(value)?;
                if !set.insert(protocol) {
                    return Err(schema_error(format!(
                        "duplicate protocol `{}` in permission.protocol",
                        protocol.name()
                    )));
                }
                Ok(())
            })?;
            if set.is_empty() {
                return Err(schema_error(
                    "permission.protocol must list at least one protocol",
                ));
            }
        }
        value => {
            return Err(schema_error(format!(
                "permission.protocol must be a string or an array, got {}",
                value.type_name()
            )));
        }
    }
    Ok(set)
}

fn protocol_value(value: Value) -> mlua::Result<PermissionProtocol> {
    let name = string_value(value, "permission.protocol")?;
    PermissionProtocol::parse(&name).ok_or_else(|| {
        let known: Vec<_> = PermissionProtocol::ALL
            .iter()
            .map(|protocol| protocol.name())
            .collect();
        schema_error(format!(
            "unknown protocol `{name}` in permission.protocol; use one of {}",
            known.join(", ")
        ))
    })
}
