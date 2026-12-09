pub(crate) mod lua;

use std::{collections::HashSet, sync::Arc};

const ENVIRONMENT_LIMIT: usize = 128;
const STARTUP_COMMAND_LIMIT: usize = 64;

/// one validated set or unset operation for Sweets-launched processes
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnvironmentVariable {
    name: String,
    value: Option<String>,
}

impl EnvironmentVariable {
    pub(crate) fn new(name: String, value: Option<String>) -> Self {
        Self { name, value }
    }

    /// environment variable name
    pub fn name(&self) -> &str {
        &self.name
    }

    /// missing value removes the variable; an empty string still sets it
    pub fn value(&self) -> Option<&str> {
        self.value.as_deref()
    }
}

#[derive(Default)]
pub(crate) struct SessionBuilder {
    environment: Vec<EnvironmentVariable>,
    layer_environment: HashSet<String>,
    startup_commands: Vec<crate::DirectCommand>,
}

impl SessionBuilder {
    pub(crate) fn push_environment(
        &mut self,
        name: String,
        value: Option<String>,
    ) -> Result<(), String> {
        validate_environment_name(&name)?;
        if !self.layer_environment.insert(name.clone()) {
            return Err(format!("duplicate environment variable `{name}`"));
        }
        if let Some(existing) = self
            .environment
            .iter_mut()
            .find(|entry| entry.name() == name)
        {
            *existing = EnvironmentVariable::new(name, value);
            return Ok(());
        }
        if self.environment.len() == ENVIRONMENT_LIMIT {
            return Err(format!(
                "environment entry count exceeds {ENVIRONMENT_LIMIT}"
            ));
        }
        self.environment.push(EnvironmentVariable::new(name, value));
        Ok(())
    }

    pub(crate) fn push_startup(&mut self, command: crate::DirectCommand) -> Result<(), String> {
        if self.startup_commands.len() == STARTUP_COMMAND_LIMIT {
            return Err(format!(
                "startup command count exceeds {STARTUP_COMMAND_LIMIT}"
            ));
        }
        self.startup_commands.push(command);
        Ok(())
    }

    pub(crate) fn begin_layer(&mut self) {
        self.layer_environment.clear();
    }

    pub(crate) fn finish(self) -> (Arc<[EnvironmentVariable]>, Arc<[crate::DirectCommand]>) {
        (self.environment.into(), self.startup_commands.into())
    }
}

fn validate_environment_name(name: &str) -> Result<(), String> {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return Err("environment variable name must not be empty".to_owned());
    };
    if !first.is_ascii_alphabetic() && first != b'_' {
        return Err(format!(
            "environment variable `{name}` must start with ASCII letter or underscore"
        ));
    }
    if bytes.any(|byte| !byte.is_ascii_alphanumeric() && byte != b'_') {
        return Err(format!(
            "environment variable `{name}` must contain only ASCII letters, digits, or underscore"
        ));
    }
    if is_reserved_environment_name(name) {
        return Err(format!(
            "environment variable `{name}` is owned by the Sweets session"
        ));
    }
    Ok(())
}

fn is_reserved_environment_name(name: &str) -> bool {
    matches!(
        name,
        "WAYLAND_DISPLAY"
            | "WAYLAND_SOCKET"
            | "DISPLAY"
            | "SWEETS_BACKEND"
            | "SWEETS_SESSION"
            | "SWEETS_SESSION_UMASK"
            | "XDG_CURRENT_DESKTOP"
            | "XDG_SESSION_DESKTOP"
            | "DESKTOP_SESSION"
            | "XDG_SESSION_TYPE"
    )
}
