use std::ffi::{OsStr, OsString};

use super::ProcessLauncher;

impl ProcessLauncher {
    pub(crate) fn activation_environment(&self) -> Vec<OsString> {
        self.activation_values()
            .into_iter()
            .map(|(name, value)| {
                let mut assignment = OsString::from(name);
                assignment.push("=");
                assignment.push(value);
                assignment
            })
            .collect()
    }

    pub(crate) fn activation_unset_names(&self) -> Vec<OsString> {
        let active = self.activation_values();
        self.managed_environment
            .iter()
            .filter(|name| !active.iter().any(|(active, _)| *active == name.as_os_str()))
            .cloned()
            .collect()
    }

    fn activation_values(&self) -> Vec<(&OsStr, &OsStr)> {
        let mut environment = self
            .environment
            .iter()
            .filter_map(|(name, value)| Some((name.as_os_str(), value.as_deref()?)))
            .filter(|(name, _)| {
                *name != OsStr::new("XCURSOR_SIZE")
                    && *name != OsStr::new("SWEETS_SOCKET")
                    && *name != OsStr::new("DISPLAY")
                    && (self.cursor_theme.is_none() || *name != OsStr::new("XCURSOR_THEME"))
            })
            .collect::<Vec<_>>();
        environment.extend([
            (
                OsStr::new("WAYLAND_DISPLAY"),
                self.wayland_display.as_os_str(),
            ),
            (OsStr::new("XCURSOR_SIZE"), self.cursor_size.as_os_str()),
            (OsStr::new("XDG_CURRENT_DESKTOP"), OsStr::new("Sweets")),
            (OsStr::new("XDG_SESSION_DESKTOP"), OsStr::new("sweets")),
            (OsStr::new("DESKTOP_SESSION"), OsStr::new("sweets")),
            (OsStr::new("XDG_SESSION_TYPE"), OsStr::new("wayland")),
            (
                OsStr::new("DISPLAY"),
                self.x11_display.as_deref().unwrap_or_default(),
            ),
        ]);
        if let Some(socket) = &self.ipc_socket {
            environment.push((OsStr::new("SWEETS_SOCKET"), socket));
        }
        if let Some(theme) = &self.cursor_theme {
            environment.push((OsStr::new("XCURSOR_THEME"), theme));
        }
        environment
    }
}

pub(super) fn owned_environment(
    environment: &[sweets_config::EnvironmentVariable],
) -> Vec<(OsString, Option<OsString>)> {
    environment
        .iter()
        .map(|entry| (entry.name().into(), entry.value().map(Into::into)))
        .collect()
}
