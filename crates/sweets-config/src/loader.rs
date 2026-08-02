use std::{
    env,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use crate::{Config, ConfigError, ConfigErrorKind, lua};

const MAX_SOURCE_BYTES: u64 = 256 * 1024;

/// Whether standard resolution used a file or the built-in defaults.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigOrigin {
    /// One or both configuration files were evaluated.
    File,
    /// No user or installed file existed, so authoritative defaults were used.
    MissingDefaults,
}

/// The result of resolving and loading the standard configuration.
#[derive(Debug)]
pub struct ConfigLoad {
    path: PathBuf,
    config: Config,
    origin: ConfigOrigin,
    watch_paths: Vec<PathBuf>,
}

impl ConfigLoad {
    /// Highest-precedence source path, or the missing user path for defaults.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Fully owned, validated configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Whether the source was present.
    pub fn origin(&self) -> ConfigOrigin {
        self.origin
    }

    /// Installed and user paths whose changes can affect a standard load.
    pub fn watch_paths(&self) -> &[PathBuf] {
        &self.watch_paths
    }

    /// Consumes the load result and returns its owned configuration.
    pub fn into_config(self) -> Config {
        self.config
    }
}

/// Resolves `$XDG_CONFIG_HOME/sweets/sweets.lua`, falling back to
/// `$HOME/.config/sweets/sweets.lua`.
pub fn resolve_user_path() -> Result<PathBuf, ConfigError> {
    resolve_from(env::var_os("XDG_CONFIG_HOME"), env::var_os("HOME"))
}

/// Resolves every path whose contents can affect [`load_user`].
///
/// The user path is always first, including when it does not exist. The
/// installed layer follows when it can be derived from the running executable.
pub fn resolve_watch_paths() -> Result<Vec<PathBuf>, ConfigError> {
    let user_path = resolve_user_path()?;
    Ok(watch_paths(&user_path, resolve_system_path().as_deref()))
}

/// Loads the installed defaults beside the binary, then applies the user file.
///
/// If neither file exists, the authoritative built-in defaults are returned.
pub fn load_user() -> Result<ConfigLoad, ConfigError> {
    let user_path = resolve_user_path()?;
    load_paths(user_path, resolve_system_path())
}

/// Loads an explicitly named file. Missing files are errors.
pub fn load_explicit(path: impl AsRef<Path>) -> Result<Config, ConfigError> {
    let path = path.as_ref();
    let source = read_source(path).map_err(|error| {
        if error.kind() == io::ErrorKind::FileTooLarge {
            source_too_large(path)
        } else {
            ConfigError::new(ConfigErrorKind::Read, Some(path.to_path_buf()), error)
        }
    })?;
    load_source(path, &source)
}

/// Evaluates source bytes under the complete sandbox and returns owned types.
pub fn load_source(path: impl AsRef<Path>, source: &[u8]) -> Result<Config, ConfigError> {
    let path = path.as_ref();
    if source.len() as u64 > MAX_SOURCE_BYTES {
        return Err(source_too_large(path));
    }
    lua::evaluate(path, source)
}

fn resolve_system_path() -> Option<PathBuf> {
    system_path_from_executable(&env::current_exe().ok()?)
}

fn system_path_from_executable(executable: &Path) -> Option<PathBuf> {
    let bin_dir = executable.parent()?;
    let prefix = bin_dir.parent()?;
    Some(prefix.join("share").join("sweets").join("sweets.lua"))
}

fn load_paths(user_path: PathBuf, system_path: Option<PathBuf>) -> Result<ConfigLoad, ConfigError> {
    let watch_paths = watch_paths(&user_path, system_path.as_deref());
    let system = match system_path {
        Some(path) => read_optional_source(&path)?.map(|source| (path, source)),
        None => None,
    };
    let user_source = read_optional_source(&user_path)?;

    match (system, user_source) {
        (Some((system_path, system_source)), Some(user_source)) => {
            let config = lua::evaluate_layers(&[
                (&system_path, &system_source),
                (&user_path, &user_source),
            ])?;
            Ok(file_load(user_path, config, watch_paths))
        }
        (None, Some(user_source)) => {
            let config = load_source(&user_path, &user_source)?;
            Ok(file_load(user_path, config, watch_paths))
        }
        (Some((system_path, system_source)), None) => {
            let config = load_source(&system_path, &system_source)?;
            Ok(file_load(system_path, config, watch_paths))
        }
        (None, None) => Ok(missing_load(user_path, watch_paths)),
    }
}

fn watch_paths(user_path: &Path, system_path: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = vec![user_path.to_path_buf()];
    if let Some(system_path) = system_path.filter(|path| *path != user_path) {
        paths.push(system_path.to_path_buf());
    }
    paths
}

fn read_optional_source(path: &Path) -> Result<Option<Vec<u8>>, ConfigError> {
    match read_source(path) {
        Ok(source) => Ok(Some(source)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Err(source_too_large(path)),
        Err(error) => Err(ConfigError::new(
            ConfigErrorKind::Read,
            Some(path.to_path_buf()),
            error,
        )),
    }
}

fn file_load(path: PathBuf, config: Config, watch_paths: Vec<PathBuf>) -> ConfigLoad {
    ConfigLoad {
        path,
        config,
        origin: ConfigOrigin::File,
        watch_paths,
    }
}

fn missing_load(path: PathBuf, watch_paths: Vec<PathBuf>) -> ConfigLoad {
    ConfigLoad {
        path,
        config: Config::default(),
        origin: ConfigOrigin::MissingDefaults,
        watch_paths,
    }
}

fn resolve_from(
    xdg_config_home: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Result<PathBuf, ConfigError> {
    let base = xdg_config_home
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            home.filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .map(|path| path.join(".config"))
        })
        .ok_or_else(|| {
            ConfigError::new(
                ConfigErrorKind::Path,
                None,
                "neither XDG_CONFIG_HOME nor HOME is set",
            )
        })?;
    if !base.is_absolute() {
        return Err(ConfigError::new(
            ConfigErrorKind::Path,
            None,
            "XDG_CONFIG_HOME and HOME must resolve to an absolute path",
        ));
    }
    Ok(base.join("sweets").join("sweets.lua"))
}

fn read_source(path: &Path) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    if file.metadata()?.len() > MAX_SOURCE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "source exceeds 256 KiB",
        ));
    }
    let mut source = Vec::new();
    file.take(MAX_SOURCE_BYTES + 1).read_to_end(&mut source)?;
    if source.len() as u64 > MAX_SOURCE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "source exceeds 256 KiB",
        ));
    }
    Ok(source)
}

fn source_too_large(path: &Path) -> ConfigError {
    ConfigError::new(
        ConfigErrorKind::SourceTooLarge,
        Some(path.to_path_buf()),
        "maximum source size is 256 KiB",
    )
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::OsString,
        path::Path,
        sync::atomic::{AtomicU64, Ordering},
    };

    use crate::{BindingAction, BindingKey, BindingModifiers, Direction, LayoutKind, ModKey};
    use xkbcommon::xkb::keysyms as key;

    use super::{load_paths, load_source, resolve_from, system_path_from_executable};

    static TEST_DIRECTORY_ID: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn centered_layout_default_and_binding_are_typed() {
        let config = load_source(
            "centered.lua",
            br#"
                sweets.layout({ default = "centered", master = 60 })
                sweets.bind("MOD+C", "layout", "centered")
            "#,
        )
        .unwrap_or_else(|error| panic!("centered config should load: {error}"));
        assert_eq!(config.layout().default_layout(), LayoutKind::Centered);
        assert_eq!(config.layout().master_percent(), 60);
        assert!(config.bindings().iter().any(|binding| {
            binding.action() == &BindingAction::SetLayout(LayoutKind::Centered)
        }));

        let error = load_source(
            "invalid-layout.lua",
            br#"sweets.layout({ default = "diagonal" })"#,
        );
        assert!(error.is_err());
    }

    #[test]
    fn path_resolution_prefers_xdg_and_falls_back_to_home() {
        let xdg = resolve_from(
            Some(OsString::from("/xdg")),
            Some(OsString::from("/home/user")),
        )
        .expect("test path should resolve");
        assert_eq!(xdg, std::path::Path::new("/xdg/sweets/sweets.lua"));

        let home = resolve_from(None, Some(OsString::from("/home/user")))
            .expect("test path should resolve");
        assert_eq!(
            home,
            std::path::Path::new("/home/user/.config/sweets/sweets.lua")
        );

        assert!(resolve_from(Some(OsString::from("relative")), None).is_err());
    }

    #[test]
    fn installed_config_path_follows_the_executable_prefix() {
        assert_eq!(
            system_path_from_executable(Path::new("/opt/sweets/bin/sweets")),
            Some(Path::new("/opt/sweets/share/sweets/sweets.lua").to_path_buf())
        );
        assert_eq!(system_path_from_executable(Path::new("sweets")), None);
    }

    #[test]
    fn missing_user_file_loads_installed_defaults() {
        let directory = test_directory();
        let user_path = directory.join("user.lua");
        let system_path = directory.join("system.lua");
        std::fs::write(
            &system_path,
            b"sweets.general({ background = \"#123456\" })",
        )
        .unwrap_or_else(|error| panic!("failed to write test config: {error}"));

        let loaded = load_paths(user_path, Some(system_path.clone()))
            .unwrap_or_else(|error| panic!("installed config should load: {error}"));

        assert_eq!(loaded.path(), system_path);
        assert_eq!(loaded.watch_paths().len(), 2);
        assert_eq!(
            loaded.config().general().background().channels(),
            [0x12, 0x34, 0x56, 255]
        );

        std::fs::remove_dir_all(&directory)
            .unwrap_or_else(|error| panic!("failed to remove test directory: {error}"));
    }

    #[test]
    fn user_config_overrides_the_installed_layer() {
        let directory = test_directory();
        let user_path = directory.join("user.lua");
        let system_path = directory.join("system.lua");
        std::fs::write(
            &system_path,
            br##"
                sweets.general({ background = "#111111", mod_key = "SUPER" })
                sweets.gaps({ inner = 10, outer = 20 })
                sweets.bind("MOD+H", "focus_left")
                sweets.bind("MOD+1", "workspace", 1)
                sweets.bind("MOD+2", "workspace", 2)
                sweets.env("LAYER_TEST", "system")
                sweets.exec_once({ "system-command" })
                sweets.monitor("DP-1", { position = { 0, 0 }, enabled = true })
                sweets.workspace(1, { monitor = "DP-1" })
                sweets.input({ natural_scroll = false, accel_speed = 0.25 })
                sweets.input("pointer", { left_handed = false })
            "##,
        )
        .unwrap_or_else(|error| panic!("failed to write system config: {error}"));
        std::fs::write(
            &user_path,
            br##"
                sweets.general({ background = "#222222", mod_key = "ALT" })
                sweets.gaps({ inner = 30 })
                sweets.bind("MOD+H", "close")
                sweets.unbind("MOD+1")
                sweets.env("LAYER_TEST", "user")
                sweets.exec_once({ "user-command" })
                sweets.monitor("DP-1", { position = { 100, 0 } })
                sweets.workspace(1, { monitor = "DP-2" })
                sweets.input({ natural_scroll = true })
                sweets.input("name:ELAN", { accel_speed = -0.5 })
            "##,
        )
        .unwrap_or_else(|error| panic!("failed to write user config: {error}"));

        let loaded = load_paths(user_path.clone(), Some(system_path))
            .unwrap_or_else(|error| panic!("layered config should load: {error}"));
        let config = loaded.config();

        assert_eq!(loaded.path(), user_path);
        assert_eq!(
            loaded.watch_paths(),
            [directory.join("user.lua"), directory.join("system.lua")]
        );
        assert_eq!(
            config.general().background().channels(),
            [0x22, 0x22, 0x22, 255]
        );
        assert_eq!(config.general().mod_key(), ModKey::Alt);
        assert_eq!(config.gaps().inner(), 30);
        assert_eq!(config.gaps().outer(), 20);

        let alt_h = BindingKey::new(BindingModifiers::new(false, false, true, false), key::KEY_h);
        assert!(config.bindings().iter().any(|binding| {
            binding.key() == alt_h && binding.action() == &BindingAction::Close
        }));
        let alt_one = BindingKey::new(BindingModifiers::new(false, false, true, false), key::KEY_1);
        assert!(
            config
                .bindings()
                .iter()
                .all(|binding| binding.key() != alt_one)
        );
        let alt_two = BindingKey::new(BindingModifiers::new(false, false, true, false), key::KEY_2);
        assert!(config.bindings().iter().any(|binding| {
            binding.key() == alt_two && binding.action() == &BindingAction::SwitchWorkspace(2)
        }));
        assert!(config.bindings().iter().all(|binding| {
            binding.action() != &BindingAction::FocusDirection(Direction::Left)
                || binding.key() != alt_h
        }));

        assert_eq!(config.environment().len(), 1);
        assert_eq!(config.environment()[0].value(), "user");
        assert_eq!(config.startup_commands().len(), 2);
        assert_eq!(config.startup_commands()[0].program(), "system-command");
        assert_eq!(config.startup_commands()[1].program(), "user-command");
        assert_eq!(config.monitor_rules().len(), 1);
        assert_eq!(config.monitor_rules()[0].position(), Some((100, 0)));
        assert_eq!(config.monitor_rules()[0].enabled(), None);
        assert_eq!(config.workspace_rules().len(), 1);
        assert_eq!(config.workspace_rules()[0].monitor(), "DP-2");
        let input = config.input().resolve("Elan Touchpad", true, true);
        assert_eq!(input.settings().natural_scroll(), Some(true));
        assert_eq!(input.settings().left_handed(), Some(false));
        assert_eq!(
            input.settings().accel_speed().map(|speed| speed.as_f64()),
            Some(-0.5)
        );
        assert_eq!(input.matched_selectors().len(), 2);

        std::fs::write(
            directory.join("system.lua"),
            br#"
                sweets.bind("MOD+B", "close")
                sweets.bind("MOD+B", "quit")
            "#,
        )
        .unwrap_or_else(|error| panic!("failed to write invalid system config: {error}"));
        let result = load_paths(
            directory.join("user.lua"),
            Some(directory.join("system.lua")),
        );
        let Err(error) = result else {
            panic!("duplicate installed binding unexpectedly passed");
        };
        assert_eq!(error.path(), Some(directory.join("system.lua").as_path()));

        std::fs::remove_dir_all(&directory)
            .unwrap_or_else(|error| panic!("failed to remove test directory: {error}"));
    }

    fn test_directory() -> std::path::PathBuf {
        let id = TEST_DIRECTORY_ID.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("sweets-config-{}-{id}", std::process::id()));
        std::fs::create_dir(&directory)
            .unwrap_or_else(|error| panic!("failed to create test directory: {error}"));
        directory
    }
}
