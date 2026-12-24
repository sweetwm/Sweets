use std::{
    env,
    path::{Path, PathBuf},
};

use crate::{
    Config, ConfigBackend, ConfigError, ConfigErrorKind, ConfigSourceGraph, SettingsMetadata,
    include::MAX_SOURCE_BYTES,
    lua::{self, FileRoot},
    source::push_unique,
};

/// whether standard resolution used a file or the built-in defaults.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigOrigin {
    /// a configuration file was evaluated.
    File,
    /// no configuration layer was present, so built-in defaults were used.
    MissingDefaults,
}

/// the result of resolving and loading the standard configuration.
#[derive(Debug)]
pub struct ConfigLoad {
    path: PathBuf,
    config: Config,
    settings: SettingsMetadata,
    origin: ConfigOrigin,
    watch_paths: Vec<PathBuf>,
    source_graph: ConfigSourceGraph,
}

impl ConfigLoad {
    /// primary source path for diagnostics and relative assets.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// fully owned, validated configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// sources and managed overrides from this same evaluation
    pub fn settings_metadata(&self) -> &SettingsMetadata {
        &self.settings
    }

    /// whether the source was present.
    pub fn origin(&self) -> ConfigOrigin {
        self.origin
    }

    /// paths whose changes can affect a standard load.
    pub fn watch_paths(&self) -> &[PathBuf] {
        &self.watch_paths
    }

    /// successful root/include source graph in declaration order.
    pub fn source_graph(&self) -> &ConfigSourceGraph {
        &self.source_graph
    }

    /// consumes the load result and returns its owned configuration.
    pub fn into_config(self) -> Config {
        self.config
    }
}

/// standard load result plus the safe source paths observed on failure.
#[derive(Debug)]
pub struct ConfigLoadAttempt {
    outcome: Result<ConfigLoad, ConfigError>,
    watch_paths: Vec<PathBuf>,
    source_graph: ConfigSourceGraph,
}

impl ConfigLoadAttempt {
    /// root paths and safe attempted include paths that can change this result.
    pub fn watch_paths(&self) -> &[PathBuf] {
        &self.watch_paths
    }

    /// bounded successful or failed source graph.
    pub fn source_graph(&self) -> &ConfigSourceGraph {
        &self.source_graph
    }

    /// borrows the result while retaining the source graph for diagnostics.
    pub fn result(&self) -> Result<&ConfigLoad, &ConfigError> {
        self.outcome.as_ref()
    }

    /// consumes the attempt and returns the ordinary load result.
    pub fn into_result(self) -> Result<ConfigLoad, ConfigError> {
        self.outcome
    }
}

/// resolves `$XDG_CONFIG_HOME/sweets/sweets.lua`, falling back to
/// `$HOME/.config/sweets/sweets.lua`.
pub fn resolve_user_path() -> Result<PathBuf, ConfigError> {
    resolve_from(env::var_os("XDG_CONFIG_HOME"), env::var_os("HOME"))
}

/// resolves every path whose contents can affect [`load_user`].
pub fn resolve_watch_paths() -> Result<Vec<PathBuf>, ConfigError> {
    let user_path = resolve_user_path()?;
    Ok(watch_paths(&user_path, resolve_system_path().as_deref()))
}

/// loads the installed, managed and user layers in that order when present
pub fn load_user() -> Result<ConfigLoad, ConfigError> {
    load_user_for(ConfigBackend::Native)
}

/// loads standard configuration resolved for the selected backend.
pub fn load_user_for(backend: ConfigBackend) -> Result<ConfigLoad, ConfigError> {
    load_user_attempt_for(backend)?.into_result()
}

/// loads the standard layers while retaining safe attempted include paths.
pub fn load_user_attempt() -> Result<ConfigLoadAttempt, ConfigError> {
    load_user_attempt_for(ConfigBackend::Native)
}

/// loads standard layers and retains attempted include paths for this backend.
pub fn load_user_attempt_for(backend: ConfigBackend) -> Result<ConfigLoadAttempt, ConfigError> {
    Ok(load_paths_attempt(
        resolve_user_path()?,
        resolve_system_path(),
        None,
        backend,
    ))
}

/// checks a candidate in place of the saved managed layer.
pub fn load_managed_attempt_for(
    path: impl AsRef<Path>,
    backend: ConfigBackend,
) -> Result<ConfigLoadAttempt, ConfigError> {
    Ok(load_paths_attempt(
        resolve_user_path()?,
        resolve_system_path(),
        Some(absolute_path(path.as_ref())?),
        backend,
    ))
}

/// loads an explicitly named file. Missing files are errors.
pub fn load_explicit(path: impl AsRef<Path>) -> Result<Config, ConfigError> {
    load_explicit_for(path, ConfigBackend::Native)
}

/// loads an explicitly named file for the selected backend
pub fn load_explicit_for(
    path: impl AsRef<Path>,
    backend: ConfigBackend,
) -> Result<Config, ConfigError> {
    load_explicit_attempt_for(path, backend)?
        .into_result()
        .map(ConfigLoad::into_config)
}

/// loads one named root while retaining its successful or failed source graph
pub fn load_explicit_attempt(path: impl AsRef<Path>) -> Result<ConfigLoadAttempt, ConfigError> {
    load_explicit_attempt_for(path, ConfigBackend::Native)
}

/// loads an explicitly named file and retains source paths for this backend
pub fn load_explicit_attempt_for(
    path: impl AsRef<Path>,
    backend: ConfigBackend,
) -> Result<ConfigLoadAttempt, ConfigError> {
    let path = absolute_path(path.as_ref())?;
    let evaluation = lua::evaluate_files(&[FileRoot::Explicit(&path)], backend);
    let mut watch_paths = vec![path.clone()];
    for source in evaluation.graph.watch_paths() {
        push_unique(&mut watch_paths, source);
    }
    let graph = evaluation.graph;
    let outcome = evaluation.outcome.map(|(config, settings)| ConfigLoad {
        path,
        config,
        settings,
        origin: ConfigOrigin::File,
        watch_paths: watch_paths.clone(),
        source_graph: graph.clone(),
    });
    Ok(ConfigLoadAttempt {
        outcome,
        watch_paths,
        source_graph: graph,
    })
}

/// evaluates source bytes under the complete sandbox and returns owned types
pub fn load_source(path: impl AsRef<Path>, source: &[u8]) -> Result<Config, ConfigError> {
    load_source_for(path, source, ConfigBackend::Native)
}

/// evaluates source bytes for the selected backend
pub fn load_source_for(
    path: impl AsRef<Path>,
    source: &[u8],
    backend: ConfigBackend,
) -> Result<Config, ConfigError> {
    let path = path.as_ref();
    if source.len() as u64 > MAX_SOURCE_BYTES {
        return Err(source_too_large(path));
    }
    lua::evaluate(path, source, backend)
}

fn resolve_system_path() -> Option<PathBuf> {
    system_path_from_executable(&env::current_exe().ok()?)
}

fn system_path_from_executable(executable: &Path) -> Option<PathBuf> {
    let bin_dir = executable.parent()?;
    let prefix = bin_dir.parent()?;
    Some(prefix.join("share").join("sweets").join("sweets.lua"))
}

#[cfg(test)]
fn load_paths(user_path: PathBuf, system_path: Option<PathBuf>) -> Result<ConfigLoad, ConfigError> {
    load_paths_attempt(user_path, system_path, None, ConfigBackend::Native).into_result()
}

fn load_paths_attempt(
    user_path: PathBuf,
    system_path: Option<PathBuf>,
    managed_candidate: Option<PathBuf>,
    backend: ConfigBackend,
) -> ConfigLoadAttempt {
    let mut watch_paths = watch_paths(&user_path, system_path.as_deref());
    let managed_path = user_path.with_file_name("managed.lua");
    let mut roots = Vec::with_capacity(3);
    roots.extend(system_path.as_deref().map(FileRoot::Installed));
    roots.push(FileRoot::Managed {
        live: &managed_path,
        candidate: managed_candidate.as_deref(),
    });
    roots.push(FileRoot::User(&user_path));
    let evaluation = lua::evaluate_files(&roots, backend);
    for path in evaluation
        .root_watch_paths
        .into_iter()
        .chain(evaluation.graph.watch_paths())
    {
        push_unique(&mut watch_paths, path);
    }
    let graph = evaluation.graph;
    let outcome = evaluation.outcome.map(|(config, settings)| {
        let (path, origin) = if graph.sources().is_empty() {
            (user_path.clone(), ConfigOrigin::MissingDefaults)
        } else {
            // only the installed or user root can configure relative assets
            let loaded = |path: &&Path| {
                graph
                    .sources()
                    .iter()
                    .any(|source| source.observed() == *path && source.canonical().is_some())
            };
            let path = Some(user_path.as_path())
                .filter(loaded)
                .or(system_path.as_deref().filter(loaded))
                .map(Path::to_owned)
                .unwrap_or_else(|| managed_candidate.unwrap_or(managed_path));
            (path, ConfigOrigin::File)
        };
        ConfigLoad {
            path,
            config,
            settings,
            origin,
            watch_paths: watch_paths.clone(),
            source_graph: graph.clone(),
        }
    });
    ConfigLoadAttempt {
        outcome,
        watch_paths,
        source_graph: graph,
    }
}

fn watch_paths(user_path: &Path, system_path: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = vec![user_path.to_path_buf()];
    if let Some(system_path) = system_path.filter(|path| *path != user_path) {
        paths.push(system_path.to_path_buf());
    }
    push_unique(&mut paths, user_path.with_file_name("managed.lua"));
    paths
}

fn absolute_path(path: &Path) -> Result<PathBuf, ConfigError> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    env::current_dir()
        .map(|directory| directory.join(path))
        .map_err(|error| ConfigError::new(ConfigErrorKind::Path, Some(path.to_path_buf()), error))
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

    use crate::{
        BindingAction, BindingButton, BindingKey, BindingKeyCode, BindingModifiers, BindingScroll,
        BindingTrigger, ConfigBackend, Direction, Edges, KeyboardTrackLayout, LayoutKind, ModKey,
        MonitorPower, MonitorPowerTarget, MonitorSelector, NewWindowPlacement, ScrollDirection,
        StackingToggle,
    };
    use xkbcommon::xkb::keysyms as key;

    use super::{
        ConfigOrigin, load_paths, load_source, load_source_for, resolve_from,
        system_path_from_executable,
    };

    static TEST_DIRECTORY_ID: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn nested_mod_resolves_bindings_gestures_and_emergency_keys_at_load_time() {
        let omitted = br#"sweets.bind("MOD+F8", "close")"#;
        let native = load_source_for("omitted.lua", omitted, ConfigBackend::Native)
            .expect("native defaults");
        let nested = load_source_for("omitted.lua", omitted, ConfigBackend::Nested)
            .expect("nested defaults");
        assert_eq!(native.bindings(), nested.bindings());

        let source = br#"
            sweets.general({ mod_key = "SUPER", mod_key_nested = "ALT" })
            sweets.bind("MOD+F8", "close")
            sweets.bind("Super+F9", "close")
            sweets.bind_mouse("MOD+BTN_LEFT", "move_window")
            sweets.bind_scroll("MOD+ScrollDown", "close")
            sweets.gesture({ fingers = 3, direction = "left", action = "workspace", mods = "MOD" })
        "#;
        let alt = BindingModifiers::new(false, false, true, false);
        let super_key = BindingModifiers::new(false, false, false, true);
        for (backend, main) in [
            (ConfigBackend::Nested, alt),
            (ConfigBackend::Native, super_key),
            (ConfigBackend::Headless, super_key),
        ] {
            let config = load_source_for("nested-mod.lua", source, backend).expect("valid config");
            assert!(config.bindings().iter().any(|binding| binding.sequence()
                == [BindingTrigger::Key(BindingKey::new(main, key::KEY_F8))]));
            assert!(config.bindings().iter().any(|binding| binding.sequence()
                == [BindingTrigger::Key(BindingKey::new(super_key, key::KEY_F9))]));
            assert!(config.bindings().iter().any(|binding| binding.sequence()
                == [BindingTrigger::Button(BindingButton::new(main, 0x110))]));
            assert!(config.bindings().iter().any(|binding| binding.sequence()
                == [BindingTrigger::Scroll(BindingScroll::new(
                    main,
                    ScrollDirection::Down
                ))]));
            assert_eq!(config.gestures().bindings()[0].modifiers(), main);
            assert!(config.bindings().iter().any(|binding| binding.sequence()
                == [BindingTrigger::Key(BindingKey::new(main, key::KEY_q))]));
        }
    }

    #[test]
    fn nested_mod_collisions_are_validated_only_for_selected_backend() {
        let source = br#"
            sweets.general({ mod_key_nested = "ALT" })
            sweets.bind("MOD+Alt+F8", "close")
        "#;
        assert!(load_source_for("collision.lua", source, ConfigBackend::Native).is_ok());
        let error = load_source_for("collision.lua", source, ConfigBackend::Nested)
            .expect_err("nested MOD duplicates explicit Alt");
        assert!(error.to_string().contains("MOD duplicates"));
    }

    #[test]
    fn physical_keys_and_level_modifiers_are_distinct_triggers() {
        let config = load_source(
            "physical.lua",
            br#"
                sweets.bind("Ctrl+h", "close")
                sweets.bind("Ctrl+code:43", "reload")
                sweets.bind("AltGr+h", "focus_left")
                sweets.bind("ISO_Level3_Shift+j", "focus_right")
                sweets.bind("Mod5+k", "focus_up")
                sweets.bind("ISO_Level5_Shift+l", "focus_down")
            "#,
        )
        .expect("physical and symbol bindings may coexist");
        let bindings = config.bindings();
        let ctrl = BindingModifiers::new(true, false, false, false);
        let level3 = BindingModifiers::with_levels(false, false, false, false, true, false);
        let level5 = BindingModifiers::with_levels(false, false, false, false, false, true);
        for (trigger, action) in [
            (
                BindingTrigger::Key(BindingKey::new(ctrl, key::KEY_h)),
                BindingAction::Close,
            ),
            (
                BindingTrigger::KeyCode(BindingKeyCode::new(ctrl, 43)),
                BindingAction::ReloadConfig,
            ),
            (
                BindingTrigger::Key(BindingKey::new(level3, key::KEY_h)),
                BindingAction::FocusDirection(Direction::Left),
            ),
            (
                BindingTrigger::Key(BindingKey::new(level3, key::KEY_j)),
                BindingAction::FocusDirection(Direction::Right),
            ),
            (
                BindingTrigger::Key(BindingKey::new(level3, key::KEY_k)),
                BindingAction::FocusDirection(Direction::Up),
            ),
            (
                BindingTrigger::Key(BindingKey::new(level5, key::KEY_l)),
                BindingAction::FocusDirection(Direction::Down),
            ),
        ] {
            assert!(
                bindings
                    .iter()
                    .any(|binding| binding.sequence() == [trigger] && binding.action() == &action)
            );
        }

        for code in ["7", "256", "-1", "nope"] {
            let source = format!("sweets.bind(\"Ctrl+code:{code}\", \"close\")");
            let error = load_source("bad-code.lua", source.as_bytes())
                .expect_err("invalid XKB code must fail");
            assert!(error.to_string().contains("8 to 255"), "{error}");
        }
        assert!(load_source("bad-code.lua", br#"sweets.bind("code:+8", "close")"#).is_err());

        let power = load_source(
            "power.lua",
            br#"sweets.bind("code:124", "spawn", { "true" })"#,
        )
        .expect("physical power key should load");
        assert!(power.binds_power_key());
    }

    #[test]
    fn keyboard_tracking_accepts_window_mode() {
        let config = load_source(
            "keyboard.lua",
            br#"sweets.keyboard({ layout = "us,lv", track_layout = "window" })"#,
        )
        .expect("window tracking should load");
        assert_eq!(
            config.keyboard().track_layout(),
            KeyboardTrackLayout::Window
        );
    }

    #[test]
    fn keyboard_tracking_rejects_unknown_mode() {
        let error = load_source(
            "keyboard.lua",
            br#"sweets.keyboard({ track_layout = "windows" })"#,
        )
        .expect_err("an unknown tracking mode must fail");
        assert!(
            error
                .to_string()
                .contains("keyboard.track_layout must be `global` or `window`")
        );
    }

    #[test]
    fn layouts_defaults_and_bindings_are_typed() {
        let config = load_source(
            "centered.lua",
            br#"
                sweets.layout({ default = "centered", master = 60, center_when_single_stack = true })
                sweets.bind("MOD+C", "layout", "centered")
            "#,
        )
        .unwrap_or_else(|error| panic!("centered config should load: {error}"));
        assert_eq!(config.layout().default_layout(), LayoutKind::Centered);
        assert_eq!(config.layout().master_percent(), 60);
        assert!(config.layout().center_when_single_stack());
        let invalid = load_source(
            "centered-invalid.lua",
            br#"sweets.layout({ center_when_single_stack = "yes" })"#,
        )
        .expect_err("the centered policy must be a boolean");
        assert!(
            invalid
                .to_string()
                .contains("layout.center_when_single_stack")
        );
        assert!(config.bindings().iter().any(|binding| {
            binding.action() == &BindingAction::SetLayout(LayoutKind::Centered)
        }));

        let columns = load_source(
            "columns.lua",
            br#"
                sweets.layout({ default = "columns" })
                sweets.bind("MOD+C", "layout", "columns")
            "#,
        )
        .unwrap_or_else(|error| panic!("columns config should load: {error}"));
        assert_eq!(columns.layout().default_layout(), LayoutKind::Columns);
        assert!(
            columns.bindings().iter().any(|binding| {
                binding.action() == &BindingAction::SetLayout(LayoutKind::Columns)
            })
        );

        let grid = load_source(
            "grid.lua",
            br#"
                sweets.layout({ default = "grid" })
                sweets.bind("MOD+G", "layout", "grid")
            "#,
        )
        .unwrap_or_else(|error| panic!("grid config should load: {error}"));
        assert_eq!(grid.layout().default_layout(), LayoutKind::Grid);
        assert!(
            grid.bindings()
                .iter()
                .any(|binding| { binding.action() == &BindingAction::SetLayout(LayoutKind::Grid) })
        );

        let monocle = load_source(
            "monocle.lua",
            br#"
                sweets.layout({ default = "monocle" })
                sweets.bind("MOD+M", "layout", "monocle")
            "#,
        )
        .unwrap_or_else(|error| panic!("monocle config should load: {error}"));
        assert_eq!(monocle.layout().default_layout(), LayoutKind::Monocle);
        assert!(
            monocle.bindings().iter().any(|binding| {
                binding.action() == &BindingAction::SetLayout(LayoutKind::Monocle)
            })
        );

        let deck = load_source(
            "deck.lua",
            br#"
                sweets.layout({ default = "deck" })
                sweets.bind("MOD+D", "layout", "deck")
            "#,
        )
        .unwrap_or_else(|error| panic!("deck config should load: {error}"));
        assert_eq!(deck.layout().default_layout(), LayoutKind::Deck);
        assert!(
            deck.bindings()
                .iter()
                .any(|binding| { binding.action() == &BindingAction::SetLayout(LayoutKind::Deck) })
        );

        let dwindle = load_source(
            "dwindle.lua",
            br#"
                sweets.layout({ default = "dwindle" })
                sweets.bind("MOD+Shift+D", "layout", "dwindle")
            "#,
        )
        .unwrap_or_else(|error| panic!("dwindle config should load: {error}"));
        assert_eq!(dwindle.layout().default_layout(), LayoutKind::Dwindle);
        assert!(
            dwindle.bindings().iter().any(|binding| {
                binding.action() == &BindingAction::SetLayout(LayoutKind::Dwindle)
            })
        );

        let error = load_source(
            "invalid-layout.lua",
            br#"sweets.layout({ default = "diagonal" })"#,
        );
        assert!(error.is_err());
    }

    #[test]
    fn phase_three_runtime_actions_cross_the_lua_boundary_as_typed_values() {
        let config = load_source(
            "runtime-actions.lua",
            br#"
                sweets.bind("MOD+A", "toggle_above")
                sweets.bind("MOD+B", "toggle_below")
                sweets.bind("MOD+O", "toggle_opacity")
                sweets.bind("MOD+G", "toggle_gaming_mode", { allow_inhibiting = false })
                sweets.bind("MOD+F", "toggle_all_floating")
                sweets.bind("MOD+P", "monitor_power", "toggle")
                sweets.bind("MOD+Ctrl+P", "monitor_power", "off", { monitor = "all" })
                sweets.bind_scroll("MOD+ScrollUp", "monitor_power", "on", { monitor = "DP-2" })
                sweets.bind_mouse("MOD+BTN_RIGHT", "monitor_power", "toggle", { monitor = { serial = "PWR1" } })
            "#,
        )
        .unwrap_or_else(|error| panic!("runtime actions should load: {error}"));
        let actions = config
            .bindings()
            .iter()
            .map(|binding| binding.action())
            .collect::<Vec<_>>();
        assert!(
            [
                BindingAction::ToggleStacking(StackingToggle::Above),
                BindingAction::ToggleStacking(StackingToggle::Below),
                BindingAction::ToggleOpacity,
                BindingAction::ToggleGamingMode,
                BindingAction::ToggleAllFloating,
                BindingAction::MonitorPower(MonitorPower::Toggle, MonitorPowerTarget::Selected),
                BindingAction::MonitorPower(MonitorPower::Off, MonitorPowerTarget::All),
                BindingAction::MonitorPower(
                    MonitorPower::On,
                    MonitorPowerTarget::Output(MonitorSelector::Connector("DP-2".to_owned())),
                ),
                BindingAction::MonitorPower(
                    MonitorPower::Toggle,
                    MonitorPowerTarget::Output(MonitorSelector::Description(
                        crate::MonitorDescription::new(None, None, Some("PWR1".to_owned()))
                            .expect("valid monitor description"),
                    )),
                ),
            ]
            .iter()
            .all(|expected| actions.contains(&expected))
        );
    }

    #[test]
    fn monitor_power_rejects_an_unknown_state() {
        let error = load_source(
            "invalid-monitor-power.lua",
            br#"sweets.bind("MOD+P", "monitor_power", "sleep")"#,
        )
        .expect_err("an unknown monitor power state must fail");
        assert!(
            error
                .to_string()
                .contains("monitor_power binding argument must be on, off, or toggle")
        );
    }

    #[test]
    fn monitor_power_rejects_invalid_targets_and_option_placements() {
        for (source, message) in [
            (
                r#"sweets.bind("MOD+P", "monitor_power", "off", { monitor = "*" })"#,
                "does not accept the fallback `*`",
            ),
            (
                r#"sweets.bind("MOD+P", "monitor_power", "off", { monitor = "" })"#,
                "monitor name must not be empty",
            ),
            (
                r#"sweets.bind("MOD+P", "monitor_power", "off", { monitor = {} })"#,
                "monitor description requires a non-empty make, model, or serial",
            ),
            (
                r#"sweets.bind("MOD+P", "close", { monitor = "all" })"#,
                "accepted only by an individual monitor_power binding",
            ),
            (
                r#"sweets.bind("MOD+P", {{"monitor_power", "off"}}, { monitor = "all" })"#,
                "accepted only by an individual monitor_power binding",
            ),
            (
                r#"sweets.bind("MOD+P", "monitor_power", "off", { monitor = "all", allow_when_locked = true })"#,
                "allow_when_locked",
            ),
        ] {
            let error = load_source("invalid-monitor-power.lua", source.as_bytes())
                .expect_err("invalid monitor power options must fail");
            assert!(error.to_string().contains(message), "{error}");
        }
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
        assert!(
            loaded
                .watch_paths()
                .contains(&directory.join("managed.lua"))
        );
        assert_eq!(
            loaded
                .config()
                .general()
                .background()
                .clear_color()
                .channels(),
            [0x12, 0x34, 0x56, 255]
        );
    }

    #[test]
    fn a_dangling_user_link_keeps_its_target_watched() {
        let directory = test_directory();
        let user_path = directory.join("user.lua");
        let system_path = directory.join("system.lua");
        std::fs::create_dir(directory.join("dotfiles"))
            .unwrap_or_else(|error| panic!("failed to create link target directory: {error}"));
        let target = directory.join("dotfiles/sweets.lua");
        std::os::unix::fs::symlink(&target, &user_path)
            .unwrap_or_else(|error| panic!("failed to link test config: {error}"));

        // with and without an installed layer, which decides whether any Lua runs
        for installed in [false, true] {
            if installed {
                std::fs::write(&system_path, b"")
                    .unwrap_or_else(|error| panic!("failed to write test config: {error}"));
            }
            let loaded = load_paths(user_path.clone(), Some(system_path.clone()))
                .unwrap_or_else(|error| panic!("a dangling user link is absent: {error}"));
            assert_eq!(loaded.origin() == ConfigOrigin::File, installed);
            assert!(loaded.watch_paths().contains(&target));

            // the watcher asks this once its watches are live
            assert!(loaded.source_graph().verify_unchanged().is_ok());
            std::fs::write(&target, b"")
                .unwrap_or_else(|error| panic!("failed to write link target: {error}"));
            assert!(loaded.source_graph().verify_unchanged().is_err());
            std::fs::remove_file(&target)
                .unwrap_or_else(|error| panic!("failed to remove link target: {error}"));
        }
    }

    #[test]
    fn missing_configuration_uses_safe_workspace_fallbacks() {
        let directory = test_directory();
        let loaded = load_paths(
            directory.join("missing-user.lua"),
            Some(directory.join("missing-system.lua")),
        )
        .unwrap_or_else(|error| panic!("missing configuration should use defaults: {error}"));

        assert_eq!(loaded.origin(), ConfigOrigin::MissingDefaults);
        assert_eq!(
            loaded.config().general().workspace_mode(),
            crate::WorkspaceMode::Shared
        );
        assert_eq!(loaded.config().general().workspace_count(), 10);
        assert!(!loaded.config().general().workspace_move_follow());
        assert!(!loaded.config().general().workspace_wrap());
        assert!(!loaded.config().general().workspace_skip_empty());
        assert!(loaded.config().general().focus_cross_monitor());
        assert!(loaded.config().general().move_cross_monitor());
        assert!(loaded.config().general().drag_center_cursor());
        assert!(!loaded.config().pointer().follow_focus());
        assert!(!loaded.config().pointer().hide_when_following());
        assert_eq!(
            loaded.config().layout().new_window(),
            NewWindowPlacement::Master
        );
    }

    #[test]
    fn a_user_layer_clears_an_installed_allow_when_locked() {
        let directory = test_directory();
        let user_path = directory.join("locked-user.lua");
        let system_path = directory.join("locked-system.lua");
        std::fs::write(
            &system_path,
            br#"
                sweets.bind("XF86AudioMute", "spawn", { "a" }, { allow_when_locked = true })
                sweets.bind("XF86AudioPlay", "spawn", { "c" }, { allow_when_locked = true })
            "#,
        )
        .unwrap_or_else(|error| panic!("failed to write system config: {error}"));
        std::fs::write(
            &user_path,
            br#"sweets.bind("XF86AudioMute", "spawn", { "b" })"#,
        )
        .unwrap_or_else(|error| panic!("failed to write user config: {error}"));

        let loaded = load_paths(user_path, Some(system_path))
            .unwrap_or_else(|error| panic!("layered config should load: {error}"));
        let config = loaded.config();
        let key = |keysym| {
            crate::BindingTrigger::Key(crate::BindingKey::new(
                crate::BindingModifiers::new(false, false, false, false),
                keysym,
            ))
        };
        let mute = config
            .bindings()
            .iter()
            .find(|binding| binding.sequence() == [key(0x1008_ff12)])
            .unwrap_or_else(|| panic!("the mute binding should be present"));
        assert!(!mute.allows_when_locked());
        let crate::BindingAction::Spawn(command) = mute.action() else {
            panic!("the overridden mute binding should still be a spawn");
        };
        assert_eq!(command.argv(), ["b"]);

        // an untouched installed binding keeps the authority it declared
        let play = config
            .bindings()
            .iter()
            .find(|binding| binding.sequence() == [key(0x1008_ff14)])
            .unwrap_or_else(|| panic!("the play binding should be present"));
        assert!(play.allows_when_locked());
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
                sweets.native({ disable_cursor_plane = false, disable_direct_scanout = true })
                sweets.gaps({ inner = 10, outer = 20 })
                sweets.layout_style("tile", {
                    border = { width = 1 },
                    gaps = { inner = 11, outer = 21, smart = true },
                    window = { corner_radius = 9 },
                })
                sweets.bind("MOD+H", "focus_left")
                sweets.bind("MOD+1", "workspace", 1)
                sweets.bind("MOD+2", "workspace", 2)
                sweets.bind("MOD+B f", "spawn", { "firefox" })
                sweets.bind("MOD+B c", "spawn", { "chromium" })
                sweets.env("LAYER_TEST", "system")
                sweets.env("LAYER_UNSET", "system")
                sweets.unset_env("LAYER_RESTORE")
                sweets.exec_once({ "system-command" })
                sweets.monitor("DP-1", { position = { 0, 0 }, enabled = true })
                sweets.workspace(1, { monitor = "DP-1" })
                sweets.input({ natural_scroll = false, accel_speed = 0.25 })
                sweets.input("pointer", { left_handed = false })
                sweets.curve("house", { 0.2, 0.3, 0.7, 0.8 })
                sweets.animations({
                    enabled = true,
                    window_move = { duration = 400, curve = { 0, 0, 1, 1 } },
                    window_close = { enabled = false, duration = 300, curve = "house" },
                    window_minimize = { enabled = false, duration = 250 },
                })
            "##,
        )
        .unwrap_or_else(|error| panic!("failed to write system config: {error}"));
        std::fs::write(
            &user_path,
            br##"
                sweets.general({
                    background = "#222222",
                    mod_key = "ALT",
                    focus_cross_monitor = false,
                    move_cross_monitor = false,
                })
                sweets.native({ disable_cursor_plane = true, disable_direct_scanout = false })
                sweets.gaps({ inner = 30 })
                sweets.layout_style("tile", {
                    border = { width = 7 },
                    gaps = { inner = 31 },
                })
                sweets.bind("MOD+H", "close")
                sweets.unbind("MOD+1")
                sweets.unbind("MOD+B f")
                sweets.env("LAYER_TEST", "user")
                sweets.unset_env("LAYER_UNSET")
                sweets.env("LAYER_RESTORE", "user")
                sweets.exec_once({ "user-command" })
                sweets.monitor("DP-1", { position = { 100, 0 } })
                sweets.workspace(1, { monitor = "DP-2" })
                sweets.input({ natural_scroll = true })
                sweets.input("name:ELAN", { accel_speed = -0.5 })
                sweets.curve("house", { 0.4, 0.5, 0.6, 0.7 })
                sweets.animations({
                    window_move = { duration = 180, curve = "house" },
                    workspace_switch = { direction = "vertical" },
                })
            "##,
        )
        .unwrap_or_else(|error| panic!("failed to write user config: {error}"));

        let loaded = load_paths(user_path.clone(), Some(system_path))
            .unwrap_or_else(|error| panic!("layered config should load: {error}"));
        let config = loaded.config();

        assert!(config.native().disable_cursor_plane());
        assert!(!config.native().disable_direct_scanout());

        assert_eq!(loaded.path(), user_path);
        assert_eq!(
            loaded.watch_paths(),
            [
                directory.join("user.lua"),
                directory.join("system.lua"),
                directory.join("managed.lua"),
            ]
        );
        assert_eq!(
            config.general().background().clear_color().channels(),
            [0x22, 0x22, 0x22, 255]
        );
        assert_eq!(config.general().mod_key(), ModKey::Alt);
        assert!(!config.general().focus_cross_monitor());
        assert!(!config.general().move_cross_monitor());
        assert_eq!(config.gaps().inner(), 30);
        assert_eq!(config.gaps().outer(), Edges::uniform(20));
        assert_eq!(
            config
                .layout_styles()
                .get(crate::LayoutKind::Tile)
                .border()
                .width(),
            Some(7)
        );
        let tile_gaps = config.layout_styles().get(crate::LayoutKind::Tile).gaps();
        assert_eq!(tile_gaps.inner(), Some(31));
        assert_eq!(tile_gaps.outer(), Some(Edges::uniform(21)));
        assert_eq!(tile_gaps.smart(), Some(true));
        assert_eq!(
            config
                .layout_styles()
                .get(crate::LayoutKind::Tile)
                .window()
                .corner_radius()
                .map(crate::CornerRadius::corners),
            Some([9; 4])
        );

        let alt_h = BindingTrigger::Key(BindingKey::new(
            BindingModifiers::new(false, false, true, false),
            key::KEY_h,
        ));
        assert!(config.bindings().iter().any(|binding| {
            binding.sequence() == [alt_h] && binding.action() == &BindingAction::Close
        }));
        let alt_one = BindingTrigger::Key(BindingKey::new(
            BindingModifiers::new(false, false, true, false),
            key::KEY_1,
        ));
        assert!(
            config
                .bindings()
                .iter()
                .all(|binding| binding.sequence() != [alt_one])
        );
        let alt_two = BindingTrigger::Key(BindingKey::new(
            BindingModifiers::new(false, false, true, false),
            key::KEY_2,
        ));
        assert!(config.bindings().iter().any(|binding| {
            binding.sequence() == [alt_two]
                && binding.action()
                    == &BindingAction::SwitchWorkspace {
                        number: 2,
                        spawn: None,
                    }
        }));
        assert!(config.bindings().iter().any(|binding| {
            binding.sequence()
                == [
                    BindingTrigger::Key(BindingKey::new(
                        BindingModifiers::new(false, false, true, false),
                        key::KEY_b,
                    )),
                    BindingTrigger::Key(BindingKey::new(
                        BindingModifiers::new(false, false, false, false),
                        key::KEY_c,
                    )),
                ]
                && matches!(
                    binding.action(),
                    BindingAction::Spawn(command) if command.program() == "chromium"
                )
        }));
        assert!(config.bindings().iter().all(|binding| {
            !matches!(
                binding.action(),
                BindingAction::Spawn(command) if command.program() == "firefox"
            )
        }));
        assert!(config.bindings().iter().all(|binding| {
            binding.action() != &BindingAction::FocusDirection(Direction::Left)
                || binding.sequence() != [alt_h]
        }));

        assert_eq!(config.environment().len(), 3);
        assert_eq!(config.environment()[0].value(), Some("user"));
        assert_eq!(config.environment()[1].value(), None);
        assert_eq!(config.environment()[2].value(), Some("user"));
        assert_eq!(config.startup_commands().len(), 2);
        assert_eq!(config.startup_commands()[0].program(), "system-command");
        assert_eq!(config.startup_commands()[1].program(), "user-command");
        assert_eq!(config.monitor_rules().len(), 1);
        assert_eq!(
            config.monitor_rules()[0].position(),
            Some(&crate::MonitorPosition::Absolute((100, 0)))
        );
        assert_eq!(config.monitor_rules()[0].enabled(), None);
        assert_eq!(config.workspace_rules().len(), 1);
        assert_eq!(
            config.workspace_rules()[0].monitors().first(),
            Some(&crate::MonitorSelector::Connector("DP-2".to_owned()))
        );
        let input = config.input().resolve("Elan Touchpad", true, true);
        assert_eq!(input.settings().natural_scroll(), Some(true));
        assert_eq!(input.settings().left_handed(), Some(false));
        assert_eq!(
            input.settings().accel_speed().map(|speed| speed.as_f64()),
            Some(-0.5)
        );
        assert_eq!(input.matched_selectors().len(), 2);
        assert!(config.animations().enabled());
        assert_eq!(
            config.animations().window_move().duration().milliseconds(),
            180
        );
        assert_eq!(
            config.animations().window_move().curve().control_points(),
            [0.4, 0.5, 0.6, 0.7]
        );
        assert_eq!(
            config.animations().window_close().curve().control_points(),
            [0.2, 0.3, 0.7, 0.8]
        );

        assert!(!config.animations().window_close().enabled());
        assert_eq!(
            config.animations().window_close().duration().milliseconds(),
            300
        );
        assert!(!config.animations().window_minimize().enabled());
        assert_eq!(
            config
                .animations()
                .window_minimize()
                .duration()
                .milliseconds(),
            250
        );
        assert_eq!(
            config.animations().workspace_switch().direction(),
            crate::WorkspaceAnimationDirection::Vertical
        );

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
    }

    #[test]
    fn a_curve_palette_crosses_the_layer_boundary_and_is_overlaid_in_place() {
        let directory = test_directory();
        let user_path = directory.join("user.lua");
        let system_path = directory.join("system.lua");
        std::fs::write(
            &system_path,
            br#"
                sweets.curve("house", { 0.2, 0.3, 0.7, 0.8 })
                sweets.curve("snappy", { 0.1, 0.1, 0.2, 1.0 })
                sweets.animations({ window_close = { curve = "house" } })
            "#,
        )
        .unwrap_or_else(|error| panic!("failed to write system config: {error}"));
        std::fs::write(
            &user_path,
            br#"
                sweets.curve("house", { 0.4, 0.5, 0.6, 0.7 })
                sweets.animations({
                    window_move = { curve = "house" },
                    window_open = { curve = "snappy" },
                })
            "#,
        )
        .unwrap_or_else(|error| panic!("failed to write user config: {error}"));

        let load = load_paths(user_path.clone(), Some(system_path))
            .unwrap_or_else(|error| panic!("layered curve palette failed to load: {error}"));
        let animations = load.config.animations();
        // declared by the installed layer, used by the user layer
        assert_eq!(
            animations.window_open().curve().control_points(),
            [0.1, 0.1, 0.2, 1.0]
        );
        // redeclared by the user layer, which reaches only its own uses
        assert_eq!(
            animations.window_move().curve().control_points(),
            [0.4, 0.5, 0.6, 0.7]
        );
        assert_eq!(
            animations.window_close().curve().control_points(),
            [0.2, 0.3, 0.7, 0.8]
        );
    }

    #[test]
    fn user_fallback_replaces_installed_fallback_as_one_rule() {
        let directory = test_directory();
        let user_path = directory.join("user.lua");
        let system_path = directory.join("system.lua");
        std::fs::write(
            &system_path,
            "sweets.monitor(\"*\", { scale = 1.5, mode = \"highest\" })",
        )
        .expect("write installed fallback");
        std::fs::write(&user_path, "sweets.monitor(\"*\", { scale = 2 })")
            .expect("write user fallback");

        let loaded = load_paths(user_path, Some(system_path)).expect("load layered fallback");
        let [rule] = loaded.config().monitor_rules() else {
            panic!("one effective fallback expected");
        };
        assert_eq!(rule.selector(), &crate::MonitorSelector::Fallback);
        assert_eq!(
            rule.mode(),
            None,
            "the installed field must not leak through"
        );
        assert_eq!(
            rule.scale()
                .and_then(crate::MonitorScaleRequest::fixed)
                .map(crate::MonitorScale::as_f64),
            Some(2.0)
        );
    }

    #[test]
    fn xwayland_primary_preference_inherits_and_can_be_cleared() {
        let directory = test_directory();
        let system = directory.join("system.lua");
        let user = directory.join("user.lua");
        std::fs::write(
            &system,
            r#"sweets.xwayland({enabled=true, primary_output="DP-2"})"#,
        )
        .expect("write installed XWayland policy");
        for (fields, expected) in [
            ("", Some("DP-2")),
            ("primary_output=false", None),
            (r#"primary_output="DP-1""#, Some("DP-1")),
        ] {
            std::fs::write(&user, format!("sweets.xwayland({{{fields}}})"))
                .expect("write user XWayland policy");
            let loaded = load_paths(user.clone(), Some(system.clone()))
                .expect("load layered XWayland policy");
            assert!(loaded.config().xwayland().enabled());
            assert_eq!(
                loaded
                    .config()
                    .xwayland()
                    .primary_output()
                    .and_then(crate::MonitorSelector::connector),
                expected,
            );
        }
    }

    #[test]
    fn mode_unmatched_policy_inherits_until_a_later_layer_sets_it() {
        let directory = test_directory();
        let system = directory.join("system.lua");
        let user = directory.join("user.lua");
        std::fs::write(
            &system,
            r#"
            sweets.mode("launch", function()
                sweets.bind("Escape", "mode", "default")
            end, { unmatched = "exit" })
        "#,
        )
        .expect("write installed mode");
        let mut previous = None;
        for (options, expected) in [
            ("", crate::BindingModeUnmatched::Exit),
            (
                ", { unmatched = \"consume\" }",
                crate::BindingModeUnmatched::Consume,
            ),
            (
                ", { unmatched = \"forward\" }",
                crate::BindingModeUnmatched::Forward,
            ),
        ] {
            std::fs::write(
                &user,
                format!("sweets.mode(\"launch\", function() end{options})"),
            )
            .expect("write user mode");
            let loaded = load_paths(user.clone(), Some(system.clone())).expect("load mode layers");
            let modes = loaded.config().binding_modes();
            assert_eq!(modes[0].unmatched(), expected);
            if let Some(previous) = previous {
                assert_ne!(previous, modes);
            }
            previous = Some(modes.to_vec());
        }
    }

    #[test]
    fn an_installed_mode_opt_out_survives_a_user_withdrawing_the_shared_key() {
        let directory = test_directory();
        let system = directory.join("system.lua");
        let user = directory.join("user.lua");
        let load = |opt_out: &str, layer: &str| {
            std::fs::write(
                &system,
                format!(
                    r#"
                    sweets.bind("F6", "close", {{ all_modes = true }})
                    sweets.bind("F8", "close")
                    sweets.mode("quiet", function()
                        sweets.unbind("{opt_out}")
                        sweets.bind("Escape", "mode", "default")
                    end)
                    "#
                ),
            )
            .expect("write installed mode");
            std::fs::write(&user, layer).expect("write user layer");
            load_paths(user.clone(), Some(system.clone()))
        };
        let binds_f6 = |bindings: &[crate::Binding]| {
            bindings.iter().any(|binding| {
                matches!(binding.sequence(), [crate::BindingTrigger::Key(key)]
                    if key.parts().1 == xkbcommon::xkb::keysyms::KEY_F6)
            })
        };

        for (layer, kept) in [
            (r#"sweets.unbind("F6")"#, false),
            (r#"sweets.bind("F6", "minimize")"#, true),
        ] {
            let loaded = load("F6", layer).expect("the installed opt-out was valid");
            assert_eq!(binds_f6(loaded.config().bindings()), kept, "{layer}");
            let mode = &loaded.config().binding_modes()[0];
            assert!(!binds_f6(mode.bindings()), "{layer}");
        }

        for (opt_out, layer) in [
            // never declared, and declared but never shared
            ("F9", r#"sweets.unbind("F6")"#),
            ("F8", r#"sweets.unbind("F8")"#),
            // this layer already withdrew the key, so its own opt-out has no target
            (
                "F6",
                r#"
                sweets.unbind("F6")
                sweets.mode("own", function()
                    sweets.unbind("F6")
                    sweets.bind("Escape", "mode", "default")
                end)
                "#,
            ),
        ] {
            let error = load(opt_out, layer).expect_err("a stray unbind must be rejected");
            assert!(
                error.to_string().contains("cannot unbind inactive trigger"),
                "{error}"
            );
        }
    }

    #[test]
    fn checks_after_evaluation_name_the_declaring_file_and_line() {
        let directory = test_directory();
        let include = |root: &str| {
            let root = directory.join(root);
            std::fs::create_dir_all(root.join("parts")).expect("create include directory");
            (root.join("sweets.lua"), root.join("parts/child.lua"))
        };
        let (system, system_child) = include("system");
        let (user, user_child) = include("user");
        let load = |installed: &str, own: &str| {
            std::fs::write(&system, installed).expect("write installed root");
            std::fs::write(&user, own).expect("write user root");
            load_paths(user.clone(), Some(system.clone())).expect_err("the candidate is invalid")
        };
        let include = r#"sweets.include("parts/child.lua")"#;
        let valid = "sweets.gaps({ inner = 1 })";

        // every declaration at fault is on line 3
        for bad in [
            "sweets.bind('F6', 'close')\nsweets.bind('f6', 'minimize')",
            "\nsweets.bind('F6', 'mode', 'resise')",
            "\nsweets.unbind('F9')",
            "sweets.bind('F6', 'close')\nsweets.bind('F6 a', 'minimize')",
            "\nsweets.mode('stuck', function()\nsweets.bind('F6', 'close') end)",
            "sweets.bind('F6', 'close', { allow_extra_modifiers = true })\n\
             sweets.bind('Shift+F6', 'close', { allow_extra_modifiers = true })",
            "\nsweets.gesture({ fingers = 3, direction = 'up',\naction = 'mode', argument = 'resise' })",
            "\nsweets.hot_corner('top-left', 'mode', 'resise')",
            "sweets.monitor('A', { position = { right_of = 'B' } })\n\
             sweets.monitor('B', { position = { left_of = 'A' } })",
        ] {
            let bad = format!("-- first line\n{bad}\n");
            for (child, root, error) in [
                (&user_child, &user, (valid, include)),
                (&system_child, &system, (include, valid)),
            ] {
                std::fs::write(child, &bad).expect("write include");
                let error = load(error.0, error.1);
                assert_eq!(error.path(), Some(child.as_path()), "{bad}{error}");
                assert_eq!(error.line(), Some(3), "{bad}{error}");
                assert!(
                    error.to_string().contains(&format!(
                        "{}:3: root {}: ",
                        child.display(),
                        root.display()
                    )),
                    "{error}"
                );
            }
            for (root, error) in [(&user, load(valid, &bad)), (&system, load(&bad, valid))] {
                assert_eq!(error.path(), Some(root.as_path()), "{bad}{error}");
                assert_eq!(error.line(), Some(3), "{bad}{error}");
                assert!(!error.to_string().contains("root "), "{error}");
            }
        }
    }

    #[test]
    fn a_conflict_across_layers_names_the_later_declaration() {
        let directory = test_directory();
        let system = directory.join("system.lua");
        let user = directory.join("user.lua");
        let shared = "\nsweets.bind('MOD+Shift+Q a', 'close', { all_modes = true })";
        let mode =
            "\n\nsweets.mode('quiet', function() sweets.bind('Escape', 'mode', 'default') end)";
        let free = "sweets.unbind('MOD+Shift+Q')";
        for (installed, own, line) in [
            // the shared sequence meets the mode's built-in quit key
            (format!("{free}{shared}"), mode.to_owned(), 3),
            (mode.to_owned(), format!("{free}{shared}"), 2),
            (
                "sweets.monitor('A', { position = { right_of = 'B' } })".to_owned(),
                "\nsweets.monitor('B', { position = { left_of = 'A' } })".to_owned(),
                2,
            ),
        ] {
            std::fs::write(&system, installed).expect("write installed layer");
            std::fs::write(&user, own).expect("write user layer");
            let error =
                load_paths(user.clone(), Some(system.clone())).expect_err("the layers conflict");
            assert_eq!(error.path(), Some(user.as_path()), "{error}");
            assert_eq!(error.line(), Some(line), "{error}");
        }
    }

    #[test]
    fn included_singletons_follow_installed_and_user_layer_boundaries() {
        let directory = test_directory();
        let user_path = directory.join("user.lua");
        let system_path = directory.join("system.lua");
        std::fs::write(&system_path, "sweets.include(\"system-general.lua\")")
            .unwrap_or_else(|error| panic!("failed to write system root: {error}"));
        std::fs::write(
            directory.join("system-general.lua"),
            "sweets.general({ background = \"#111111\", mod_key = \"SUPER\" })",
        )
        .unwrap_or_else(|error| panic!("failed to write system include: {error}"));
        std::fs::write(&user_path, "sweets.include(\"user-general.lua\")")
            .unwrap_or_else(|error| panic!("failed to write user root: {error}"));
        std::fs::write(
            directory.join("user-general.lua"),
            "sweets.general({ background = \"#222222\", mod_key = \"ALT\" })",
        )
        .unwrap_or_else(|error| panic!("failed to write user include: {error}"));

        let loaded = load_paths(user_path, Some(system_path))
            .unwrap_or_else(|error| panic!("layered includes should load: {error}"));
        assert_eq!(
            loaded
                .config()
                .general()
                .background()
                .clear_color()
                .channels(),
            [0x22, 0x22, 0x22, 255]
        );
        assert_eq!(loaded.config().general().mod_key(), ModKey::Alt);
        assert_eq!(loaded.source_graph().sources().len(), 4);
    }

    #[test]
    fn managed_gaps_overlay_installed_and_yield_to_user_fields()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = test_directory();
        let system = directory.join("installed.lua");
        let managed = directory.join("managed.lua");
        let user = directory.join("sweets.lua");
        std::fs::write(
            &system,
            "user_gap = 30\nsweets.gaps({ inner = 10, outer = 11, smart = true })",
        )?;
        std::fs::write(
            &managed,
            "-- Generated by Sweets settings\nsweets.gaps({ inner = 20, outer = 21 })",
        )?;
        std::fs::write(&user, "sweets.gaps({ inner = user_gap })")?;

        let loaded = load_paths(user.clone(), Some(system.clone()))?;
        let gaps = loaded.config().gaps();
        assert_eq!(gaps.inner(), 30);
        assert_eq!(gaps.outer(), Edges::uniform(21));
        assert!(gaps.smart());
        let settings = loaded.settings_metadata();
        assert_eq!(settings.gaps_inner.source, crate::ConfigLayer::User);
        assert_eq!(settings.gaps_inner.managed_value, Some(20));
        assert_eq!(settings.gaps_outer.source, crate::ConfigLayer::Managed);
        assert_eq!(settings.gaps_smart.source, crate::ConfigLayer::Installed);
        let sources = loaded
            .source_graph()
            .sources()
            .iter()
            .map(crate::ConfigSource::observed)
            .collect::<Vec<_>>();
        assert_eq!(sources, [&system, &managed, &user]);

        std::fs::remove_file(&user)?;
        let loaded = load_paths(user, Some(system.clone()))?;
        assert_eq!(loaded.config().gaps().inner(), 20);
        assert_eq!(loaded.path(), system);
        Ok(())
    }

    /// a per-test temporary directory, removed when the guard drops
    struct TestDirectory {
        path: std::path::PathBuf,
    }

    impl TestDirectory {
        fn join(&self, name: &str) -> std::path::PathBuf {
            self.path.join(name)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            // panicking here would abort the process while the harness is
            // already unwinding a failed assertion, replacing a legible test
            // failure with a crash
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn test_directory() -> TestDirectory {
        let id = TEST_DIRECTORY_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("sweets-config-{}-{id}", std::process::id()));
        std::fs::create_dir(&path)
            .unwrap_or_else(|error| panic!("failed to create test directory: {error}"));
        TestDirectory { path }
    }
}
