use std::{
    env,
    ffi::{OsStr, OsString},
};

use rustix::fs::{Mode, RawMode};
use sweets_session::SESSION_UMASK_ENV;
use tracing::debug;

use super::ProcessLauncher;

pub(super) fn login_umask() -> Option<Mode> {
    let value = env::var_os(SESSION_UMASK_ENV)?;
    let mask = value
        .to_str()
        .and_then(|value| RawMode::from_str_radix(value, 8).ok())
        .filter(|bits| *bits <= 0o777)
        .map(Mode::from);
    if mask.is_none() {
        debug!("ignoring invalid login umask");
    }
    mask
}

impl ProcessLauncher {
    /// names only: any user can read a command line, so the helper takes the values from
    /// the environment `configure` gives it. An absent `DISPLAY` is not in there, and an
    /// empty value has nothing to hide
    pub(crate) fn activation_environment(&self) -> Vec<OsString> {
        self.activation_values()
            .into_iter()
            .map(|(name, value)| {
                let mut argument = OsString::from(name);
                if value.is_empty() {
                    argument.push("=");
                }
                argument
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

    pub(super) fn activation_values(&self) -> Vec<(&OsStr, &OsStr)> {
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
