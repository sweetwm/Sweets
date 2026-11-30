use mlua::Value;

use crate::{
    OpeningPolicy, RulePosition, RuleSize, WORKSPACE_COUNT_MAX,
    lua::{boolean_value, for_each_field, integer_value, schema_error},
    rule::lua::{parse_position, parse_size},
};

use super::{DirectCommand, lua::parse_direct_command};

/// immutable opening values carried by one spawn activation token
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LaunchOverride {
    workspace: Option<u8>,
    floating: Option<bool>,
    size: Option<RuleSize>,
    position: Option<RulePosition>,
}

impl LaunchOverride {
    pub fn workspace(self) -> Option<u8> {
        self.workspace
    }

    /// compose launch geometry without changing the retained rule decision
    pub fn apply(self, rule: &OpeningPolicy) -> OpeningPolicy {
        if rule.pinned() == Some(true) && self.floating == Some(false) {
            return rule.clone();
        }
        let mut policy = rule.clone();
        if self.floating == Some(false) {
            policy.size = None;
            policy.position = None;
        }
        policy.floating = self.floating.or(rule.floating());
        policy.size = self.size.or(policy.size);
        policy.position = self.position.or(policy.position);
        policy
    }
}

pub(super) fn parse_spawn(value: Value) -> mlua::Result<DirectCommand> {
    let Value::Table(table) = &value else {
        return parse_direct_command(value, "spawn");
    };
    if table.raw_len() > 0 {
        return parse_direct_command(value, "spawn");
    }
    let mut command = None;
    let mut opening = LaunchOverride {
        workspace: None,
        floating: None,
        size: None,
        position: None,
    };
    for_each_field(table.clone(), "spawn", |key, value| {
        match key.as_str() {
            "command" => command = Some(parse_direct_command(value, "spawn command")?),
            "workspace" => {
                opening.workspace =
                    Some(
                        integer_value(value, "spawn workspace", 1, i32::from(WORKSPACE_COUNT_MAX))?
                            as u8,
                    );
            }
            "floating" => opening.floating = Some(boolean_value(value, "spawn floating")?),
            "size" => opening.size = Some(parse_size(value, "spawn size")?),
            "position" => opening.position = Some(parse_position(value, "spawn position")?),
            _ => return Err(schema_error(format!("unknown spawn field `{key}`"))),
        }
        Ok(())
    })?;
    let mut command = command.ok_or_else(|| schema_error("spawn requires command"))?;
    let geometry = opening.size.is_some() || opening.position.is_some();
    if geometry && opening.floating == Some(false) {
        return Err(schema_error(
            "spawn with floating = false cannot set size or position; remove both fields for a tiled launch",
        ));
    }
    if geometry {
        opening.floating = Some(true);
    }
    if opening.floating.is_none() && opening.workspace.is_none() {
        return Err(schema_error(
            "named spawn requires workspace, floating, size, or position",
        ));
    }
    command.opening = Some(opening);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::{BindingAction, ViewIdentity, load_source};

    #[test]
    fn launch_geometry_is_closed_and_composes_without_rewriting_rules() {
        for invalid in [
            "command = { 'foot' }, floating = false, size = { 900, 600 }",
            "command = { 'foot' }, floating = false, position = 'center'",
            "command = { 'foot' }, size = { 0, 600 }",
            "command = { 'foot' }, size = { 0/0, 600 }",
            "command = { 'foot' }, floating = 'yes'",
            "command = { 'foot' }, workspace = 0",
            "command = { 'foot' }, workspace = 11",
            "command = { 'foot' }, workspace = 2.5",
            "command = { 'foot' }, workspace = '2'",
            "command = { 'foot' }",
            "floating = true",
            "'foot', floating = true",
        ] {
            let source = format!("sweets.bind('MOD+F12', 'spawn', {{ {invalid} }})");
            let error = load_source(Path::new("/test/spawn.lua"), source.as_bytes())
                .expect_err("invalid launch must be rejected");
            if invalid.contains("floating = false") {
                assert!(
                    error
                        .to_string()
                        .contains("remove both fields for a tiled launch")
                );
            }
        }
        let source = b"sweets.bind('MOD+F12', 'spawn', { command = { 'foot' }, workspace = 2 })";
        let config =
            load_source(Path::new("/test/spawn.lua"), source).expect("workspace-only launch");
        assert!(config.bindings().iter().any(|binding| {
            matches!(binding.action(), BindingAction::Spawn(command)
                if command.opening().and_then(crate::LaunchOverride::workspace) == Some(2))
        }));
        for choice in ["floating = false", "size = { 900, 600 }"] {
            let source = format!(
                "sweets.bind('MOD+F12', 'spawn', {{ command = {{ 'foot' }}, {choice} }})\n\
                 sweets.window_rule({{ app_id = 'app', floating = true, workspace = 3,\
                 size = {{ 400, 300 }}, position = 'top-left' }})"
            );
            let config =
                load_source(Path::new("/test/spawn.lua"), source.as_bytes()).expect("launch loads");
            let launch = config
                .bindings()
                .iter()
                .find_map(|binding| match binding.action() {
                    BindingAction::Spawn(command) => command.opening(),
                    _ => None,
                })
                .expect("launch override");
            let rule = config
                .resolve_opening_policy(&ViewIdentity::xdg(
                    Some("app".to_owned()),
                    None,
                    false,
                    false,
                ))
                .expect("rule resolves");
            let effective = launch.apply(&rule);
            assert_eq!(rule.size().expect("rule size").width().value(), 400.0);
            assert_eq!(effective.workspace(), Some(3));
            if choice == "floating = false" {
                assert_eq!(effective.floating(), Some(false));
                assert!(effective.size().is_none() && effective.position().is_none());
            } else {
                assert_eq!(effective.floating(), Some(true));
                assert_eq!(
                    effective.size().expect("launch size").width().value(),
                    900.0
                );
                assert_eq!(effective.position(), rule.position());
            }
        }
    }
}
