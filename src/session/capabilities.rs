use std::{
    env, fs,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
};

use nix::unistd::{AccessFlags, access};

#[derive(Debug, Default)]
pub(super) struct SessionCapabilities {
    pub(super) dbus_update: Option<PathBuf>,
    pub(super) systemctl: Option<PathBuf>,
    pub(super) systemd_run: Option<PathBuf>,
    pub(super) systemd_inhibit: Option<PathBuf>,
    pub(super) systemd_user: bool,
}

impl SessionCapabilities {
    pub(super) fn detect() -> Self {
        let runtime_dir = env::var_os("XDG_RUNTIME_DIR");
        let path = env::var_os("PATH");
        Self::detect_at(
            Path::new("/run/systemd/system"),
            runtime_dir.as_deref().map(Path::new),
            path.as_deref().map(Path::new),
        )
    }

    fn detect_at(system_dir: &Path, runtime_dir: Option<&Path>, path: Option<&Path>) -> Self {
        let dbus_update = find_executable("dbus-update-activation-environment", path);
        let systemctl = find_executable("systemctl", path);
        let systemd_run = find_executable("systemd-run", path);
        let systemd_inhibit = find_executable("systemd-inhibit", path);
        let private_socket = runtime_dir
            .map(|directory| directory.join("systemd/private"))
            .and_then(|path| fs::metadata(path).ok())
            .is_some_and(|metadata| metadata.file_type().is_socket());
        Self::from_probes(
            system_dir.is_dir(),
            private_socket,
            dbus_update,
            systemctl,
            systemd_run,
            systemd_inhibit,
        )
    }

    fn from_probes(
        systemd_boot: bool,
        private_socket: bool,
        dbus_update: Option<PathBuf>,
        systemctl: Option<PathBuf>,
        systemd_run: Option<PathBuf>,
        systemd_inhibit: Option<PathBuf>,
    ) -> Self {
        let systemd_user = systemd_boot && private_socket && systemctl.as_ref().is_some();
        Self {
            dbus_update,
            systemctl,
            systemd_run,
            systemd_inhibit,
            systemd_user,
        }
    }
}

fn find_executable(name: &str, path: Option<&Path>) -> Option<PathBuf> {
    let path = path.unwrap_or_else(|| Path::new("/usr/bin:/bin"));
    env::split_paths(path).find_map(|directory| {
        let candidate = directory.join(name);
        let metadata = fs::metadata(&candidate).ok()?;
        (metadata.is_file() && access(&candidate, AccessFlags::X_OK).is_ok()).then_some(candidate)
    })
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{self, File},
        os::unix::fs::PermissionsExt,
        path::PathBuf,
        process,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::{SessionCapabilities, find_executable};

    static NEXT_DIRECTORY: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn systemd_scope_requires_complete_runtime_capabilities() {
        let fixture = Fixture::new();
        let full = SessionCapabilities::from_probes(
            true,
            true,
            find_executable(
                "dbus-update-activation-environment",
                Some(&fixture.path_dir),
            ),
            find_executable("systemctl", Some(&fixture.path_dir)),
            find_executable("systemd-run", Some(&fixture.path_dir)),
            find_executable("systemd-inhibit", Some(&fixture.path_dir)),
        );
        assert!(full.systemd_user);
        assert!(full.dbus_update.is_some());
        assert!(full.systemctl.is_some());
        assert!(full.systemd_run.is_some());

        fs::remove_file(fixture.path_dir.join("systemd-run"))
            .unwrap_or_else(|error| panic!("test executable must be removable: {error}"));
        let without_runner = SessionCapabilities::from_probes(
            true,
            true,
            find_executable(
                "dbus-update-activation-environment",
                Some(&fixture.path_dir),
            ),
            find_executable("systemctl", Some(&fixture.path_dir)),
            find_executable("systemd-run", Some(&fixture.path_dir)),
            find_executable("systemd-inhibit", Some(&fixture.path_dir)),
        );
        assert!(without_runner.systemd_user);
        assert!(without_runner.systemd_run.is_none());

        let without_socket = SessionCapabilities::from_probes(
            true,
            false,
            full.dbus_update,
            full.systemctl,
            full.systemd_run,
            full.systemd_inhibit,
        );
        assert!(!without_socket.systemd_user);
    }

    struct Fixture {
        root: PathBuf,
        path_dir: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let serial = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "sweets-session-capabilities-{}-{serial}",
                process::id()
            ));
            let system_dir = root.join("system");
            let path_dir = root.join("bin");
            fs::create_dir_all(&system_dir)
                .unwrap_or_else(|error| panic!("test system directory must be created: {error}"));
            fs::create_dir_all(&path_dir)
                .unwrap_or_else(|error| panic!("test PATH directory must be created: {error}"));
            for command in [
                "dbus-update-activation-environment",
                "systemctl",
                "systemd-run",
                "systemd-inhibit",
            ] {
                let path = path_dir.join(command);
                File::create(&path)
                    .unwrap_or_else(|error| panic!("test executable must be created: {error}"));
                fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                    .unwrap_or_else(|error| panic!("test executable mode must be set: {error}"));
            }
            Self { root, path_dir }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.root)
                .unwrap_or_else(|error| panic!("test fixture must be removed: {error}"));
        }
    }
}
