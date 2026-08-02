/// Environment entries that must not cross into a new Sweets login session.
///
/// The list is deliberately limited to compositor endpoints, desktop-session
/// identity left by another environment, and one-shot launch tokens. Toolkit
/// preferences and shared service sockets are not session-stale state.
pub const STALE_SESSION_NAMES: &[&str] = &[
    "WAYLAND_DISPLAY",
    "WAYLAND_SOCKET",
    "DISPLAY",
    "SWEETS_SOCKET",
    "HYPRLAND_INSTANCE_SIGNATURE",
    "HYPRLAND_CMD",
    "SWAYSOCK",
    "I3SOCK",
    "NIRI_SOCKET",
    "WAYFIRE_SOCKET",
    "_WAYFIRE_SOCKET",
    "LABWC_PID",
    "GNOME_SETUP_DISPLAY",
    "SESSION_MANAGER",
    "GNOME_DESKTOP_SESSION_ID",
    "GNOME_SHELL_SESSION_MODE",
    "KDE_FULL_SESSION",
    "KDE_SESSION_VERSION",
    "KDE_SESSION_UID",
    "XDG_ACTIVATION_TOKEN",
    "DESKTOP_STARTUP_ID",
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::STALE_SESSION_NAMES;

    #[test]
    fn stale_session_names_are_unique_valid_environment_names() {
        let mut unique = BTreeSet::new();
        for name in STALE_SESSION_NAMES {
            assert!(unique.insert(name), "duplicate environment name: {name}");
            let mut bytes = name.bytes();
            assert!(
                bytes
                    .next()
                    .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
                    && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'),
                "invalid environment name: {name}"
            );
        }
    }
}
