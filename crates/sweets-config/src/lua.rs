use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

use mlua::{ChunkMode, Error as LuaError, Lua, LuaOptions, StdLib, Table, Value};
use sha2::{Digest, Sha256};

use crate::{
    Config, ConfigError, ConfigErrorKind, ConfigLayer, ConfigSourceGraph, Rgba, SettingsMetadata,
    binding::BindingBuilder,
    include::{SourceLoader, has_managed_marker},
    layer_rule::LayerRuleBuilder,
    limits,
    origin::Origin,
    output::OutputBuilder,
    rule::WindowRuleBuilder,
    session::SessionBuilder,
};

const TABLE_FIELD_LIMIT: usize = 32;
const STRING_LIMIT_BYTES: usize = 256;

#[derive(Clone, Copy)]
pub(crate) enum SettingFields {
    All,
    Managed,
}

#[derive(Default)]
pub(crate) struct Candidate {
    pub(crate) config: Config,
    pub(crate) layer: ConfigLayer,
    layer_index: usize,
    declarations: usize,
    pub(crate) settings: SettingsMetadata,
    general_seen: bool,
    native_seen: bool,
    xwayland_seen: bool,
    layout_seen: bool,
    layout_style_seen: [bool; crate::LayoutKind::ALL.len()],
    pub(crate) gaps_seen: bool,
    pub(crate) border_seen: bool,
    pub(crate) blur_seen: bool,
    pub(crate) shadow_seen: bool,
    pub(crate) animations_seen: bool,
    pub(crate) curves: crate::animation::curve::CurveRegistry,
    pub(crate) window_seen: bool,
    pub(crate) notify_seen: bool,
    pub(crate) mode_indicator_seen: bool,
    pub(crate) bindings_overlay_seen: bool,
    pub(crate) recent_windows_seen: bool,
    pub(crate) overview_seen: bool,
    pub(crate) special_seen: bool,
    pub(crate) scratchpad_seen: Vec<crate::ScratchpadName>,
    pub(crate) scrolling_seen: bool,
    pub(crate) tabs_seen: bool,
    pub(crate) cursor_seen: bool,
    pub(crate) pointer_seen: bool,
    pub(crate) permissions_seen: bool,
    keyboard_seen: bool,
    binding_builder: BindingBuilder,
    switch_binding_builder: crate::switch::SwitchBindingBuilder,
    input_builder: crate::input::InputBuilder,
    gesture_builder: crate::gesture::lua::GestureBuilder,
    hot_corner_builder: crate::hot_corner::lua::Builder,
    session_builder: SessionBuilder,
    output_builder: OutputBuilder,
    rule_builder: WindowRuleBuilder,
    layer_rule_builder: LayerRuleBuilder,
    permission_builder: crate::permission::lua::PermissionRuleBuilder,
    /// reads files a declaration names, such as a shader; absent for an in-memory source
    pub(crate) sources: Option<Rc<RefCell<SourceLoader>>>,
}

impl Candidate {
    /// stamps the declaration being made with its file, line and order
    pub(crate) fn origin(&mut self, lua: &Lua) -> Origin {
        self.declarations += 1;
        Origin::capture(lua, self.layer_index, self.declarations)
    }

    pub(crate) fn binding_builder_mut(&mut self) -> &mut BindingBuilder {
        &mut self.binding_builder
    }

    pub(crate) fn switch_binding_builder_mut(
        &mut self,
    ) -> &mut crate::switch::SwitchBindingBuilder {
        &mut self.switch_binding_builder
    }

    pub(crate) fn session_builder_mut(&mut self) -> &mut SessionBuilder {
        &mut self.session_builder
    }

    pub(crate) fn output_builder_mut(&mut self) -> &mut OutputBuilder {
        &mut self.output_builder
    }

    pub(crate) fn input_builder_mut(&mut self) -> &mut crate::input::InputBuilder {
        &mut self.input_builder
    }

    pub(crate) fn gesture_builder_mut(&mut self) -> &mut crate::gesture::lua::GestureBuilder {
        &mut self.gesture_builder
    }

    pub(crate) fn hot_corner_builder_mut(&mut self) -> &mut crate::hot_corner::lua::Builder {
        &mut self.hot_corner_builder
    }

    pub(crate) fn rule_builder_mut(&mut self) -> &mut WindowRuleBuilder {
        &mut self.rule_builder
    }

    pub(crate) fn layer_rule_builder_mut(&mut self) -> &mut LayerRuleBuilder {
        &mut self.layer_rule_builder
    }

    pub(crate) fn permission_builder_mut(
        &mut self,
    ) -> &mut crate::permission::lua::PermissionRuleBuilder {
        &mut self.permission_builder
    }

    pub(crate) fn mark_deprecated_rule_api(&mut self) {
        self.config.mark_deprecated_rule_api();
    }

    pub(crate) fn mark_deprecated_appearance_rule_api(&mut self) {
        self.config.mark_deprecated_appearance_rule_api();
    }

    pub(crate) fn mark_layout_style_seen(&mut self, layout: crate::LayoutKind) -> mlua::Result<()> {
        let seen = &mut self.layout_style_seen[layout.style_index()];
        if *seen {
            return Err(schema_error(format!(
                "sweets.layout_style may configure `{}` only once",
                layout.name()
            )));
        }
        *seen = true;
        Ok(())
    }

    fn begin_layer(&mut self) {
        self.layer_index += 1;
        self.general_seen = false;
        self.native_seen = false;
        self.xwayland_seen = false;
        self.layout_seen = false;
        self.layout_style_seen = [false; crate::LayoutKind::ALL.len()];
        self.gaps_seen = false;
        self.border_seen = false;
        self.blur_seen = false;
        self.shadow_seen = false;
        self.animations_seen = false;
        // the registry is not cleared: an installed layer may ship a palette a
        // user layer draws on, and a redeclaration overlays it.
        self.curves.begin_layer();
        self.window_seen = false;
        self.notify_seen = false;
        self.mode_indicator_seen = false;
        self.bindings_overlay_seen = false;
        self.recent_windows_seen = false;
        self.overview_seen = false;
        self.special_seen = false;
        self.scratchpad_seen.clear();
        self.scrolling_seen = false;
        self.tabs_seen = false;
        self.cursor_seen = false;
        self.pointer_seen = false;
        self.permissions_seen = false;
        self.keyboard_seen = false;
        self.input_builder.begin_layer();
        self.gesture_builder.begin_layer();
        self.binding_builder.begin_layer();
        self.session_builder.begin_layer();
        self.output_builder.begin_layer();
    }
}

pub(super) fn evaluate(
    path: &Path,
    source: &[u8],
    backend: crate::ConfigBackend,
) -> Result<Config, ConfigError> {
    evaluate_layers(&[(path, source)], backend)
}

pub(crate) fn evaluate_layers(
    sources: &[(&Path, &[u8])],
    backend: crate::ConfigBackend,
) -> Result<Config, ConfigError> {
    let Some((first_path, _)) = sources.first() else {
        return Ok(Config::default_for(backend));
    };
    let last_path = sources.last().map(|(path, _)| *path).unwrap_or(first_path);
    let (lua, candidate) = prepare(first_path, None, backend)?;
    for (index, (path, source)) in sources.iter().enumerate() {
        if index > 0 {
            candidate.borrow_mut().begin_layer();
        }
        lua.load(*source)
            .set_name(path.to_string_lossy())
            .set_mode(ChunkMode::Text)
            .exec()
            .map_err(|error| invalid(path, error))?;
    }
    let config = finish_candidate(&candidate, backend, |layer| {
        sources
            .get(layer)
            .map(|(path, _)| *path)
            .unwrap_or(last_path)
    })?;
    drop(lua);
    Ok(config)
}

pub(crate) struct FileEvaluation {
    pub(crate) outcome: Result<(Config, SettingsMetadata), ConfigError>,
    pub(crate) graph: ConfigSourceGraph,
    pub(crate) root_watch_paths: Vec<PathBuf>,
}

#[derive(Clone, Copy)]
pub(crate) enum FileRoot<'a> {
    Installed(&'a Path),
    User(&'a Path),
    /// a file named on the command line, which must exist
    Explicit(&'a Path),
    Managed {
        live: &'a Path,
        candidate: Option<&'a Path>,
    },
}

impl<'a> FileRoot<'a> {
    fn path(self) -> &'a Path {
        match self {
            Self::Installed(path) | Self::User(path) | Self::Explicit(path) => path,
            Self::Managed { live, candidate } => candidate.unwrap_or(live),
        }
    }

    fn layer(self) -> ConfigLayer {
        match self {
            Self::Installed(_) => ConfigLayer::Installed,
            Self::User(_) | Self::Explicit(_) => ConfigLayer::User,
            Self::Managed { .. } => ConfigLayer::Managed,
        }
    }
}

pub(crate) fn evaluate_files(
    roots: &[FileRoot<'_>],
    backend: crate::ConfigBackend,
) -> FileEvaluation {
    let sources = Rc::new(RefCell::new(SourceLoader::new()));
    let selected = select_file_roots(roots, &mut sources.borrow_mut());
    let outcome = selected.and_then(|selected| {
        if let Some(first) = selected.first() {
            evaluate_file_roots(&selected, first.path(), Rc::clone(&sources), backend)
        } else {
            if let Some(root) = roots.first() {
                sources
                    .borrow()
                    .graph()
                    .verify_unchanged()
                    .map_err(|error| source_error(root.path(), error))?;
            }
            Ok((Config::default_for(backend), SettingsMetadata::default()))
        }
    });
    let sources = sources.borrow();
    FileEvaluation {
        outcome,
        graph: sources.graph().clone(),
        root_watch_paths: sources.root_watch_paths().to_vec(),
    }
}

fn select_file_roots<'a>(
    roots: &[FileRoot<'a>],
    sources: &mut SourceLoader,
) -> Result<Vec<FileRoot<'a>>, ConfigError> {
    let mut selected = Vec::with_capacity(roots.len());
    for root in roots.iter().copied() {
        match root {
            FileRoot::Installed(path) | FileRoot::User(path) => {
                let present = sources.observe_root(path).map_err(|error| {
                    ConfigError::new(ConfigErrorKind::Read, Some(path.to_path_buf()), error)
                })?;
                if !present {
                    continue;
                }
            }
            FileRoot::Managed { live, candidate } => {
                let marked = sources
                    .reserve_managed(live, false)
                    .map_err(|error| source_error(live, error))?;
                if let Some(path) = candidate {
                    if path != live || !marked {
                        sources
                            .reserve_managed(path, true)
                            .map_err(|error| source_error(path, error))?;
                    }
                } else if !marked {
                    continue;
                }
            }
            FileRoot::Explicit(_) => {}
        }
        selected.push(root);
    }
    Ok(selected)
}

fn evaluate_file_roots(
    roots: &[FileRoot<'_>],
    first_path: &Path,
    sources: Rc<RefCell<SourceLoader>>,
    backend: crate::ConfigBackend,
) -> Result<(Config, SettingsMetadata), ConfigError> {
    let (lua, candidate) = prepare(first_path, Some(Rc::clone(&sources)), backend)?;
    let mut root_paths = Vec::with_capacity(roots.len());
    for (index, root) in roots.iter().copied().enumerate() {
        let path = root.path();
        let layer = root.layer();
        {
            let mut candidate = candidate.borrow_mut();
            if index > 0 {
                candidate.begin_layer();
            }
            candidate.layer = layer;
        }
        let source = sources
            .borrow_mut()
            .enter_root(path)
            .map_err(|error| source_error(path, error))?;
        root_paths.push(source.canonical.clone());
        let execution = if layer == ConfigLayer::Managed {
            evaluate_managed(&source.canonical, &source.bytes, Rc::clone(&candidate))
        } else {
            execute_chunk(&lua, &source.canonical, &source.bytes)
        };
        if let Err(error) = execution {
            sources.borrow_mut().mark_failure(&source.canonical);
            sources.borrow_mut().leave();
            let failure = sources
                .borrow()
                .failure_path()
                .map(Path::to_path_buf)
                .unwrap_or(source.canonical);
            let kind = if sources.borrow().failure_is_source_limit() {
                ConfigErrorKind::SourceTooLarge
            } else {
                ConfigErrorKind::Invalid
            };
            return Err(error_with_root(kind, first_path, &failure, error));
        }
        if layer == ConfigLayer::Managed {
            candidate.borrow_mut().settings.managed_revision =
                Some(format!("{:x}", Sha256::digest(&source.bytes)));
        }
        sources.borrow_mut().leave();
    }
    sources
        .borrow()
        .graph()
        .verify_unchanged()
        .map_err(|error| source_error(first_path, error))?;
    let fallback = root_paths
        .last()
        .map(std::path::PathBuf::as_path)
        .unwrap_or(first_path);
    let config = finish_candidate(&candidate, backend, |layer| {
        root_paths
            .get(layer)
            .map(std::path::PathBuf::as_path)
            .unwrap_or(fallback)
    })?;
    drop(lua);
    let settings = std::mem::take(&mut candidate.borrow_mut().settings);
    Ok((config, settings))
}

fn execute_chunk(lua: &Lua, path: &Path, bytes: &[u8]) -> mlua::Result<()> {
    lua.load(bytes)
        .set_name(path.to_string_lossy())
        .set_mode(ChunkMode::Text)
        .exec()
}

fn evaluate_managed(
    path: &Path,
    bytes: &[u8],
    candidate: Rc<RefCell<Candidate>>,
) -> mlua::Result<()> {
    if !has_managed_marker(bytes) {
        return Err(schema_error(
            "managed header changed during evaluation; retry after saves settle",
        ));
    }
    let lua = sandbox()?;
    let sweets = lua.create_table()?;
    crate::gaps::lua::install(&lua, &sweets, Rc::clone(&candidate), SettingFields::Managed)?;
    crate::border::lua::install(&lua, &sweets, Rc::clone(&candidate), SettingFields::Managed)?;
    crate::shadow::lua::install(&lua, &sweets, candidate, SettingFields::Managed)?;
    let metatable = lua.create_table()?;
    metatable.set(
        "__index",
        lua.create_function(|_, (_, key): (Table, mlua::String)| {
            Err::<Value, _>(schema_error(format!(
                "sweets.{} is unavailable in managed settings; use sweets.gaps, sweets.border or sweets.shadow",
                key.display()
            )))
        })?,
    )?;
    sweets.set_metatable(Some(metatable))?;
    lua.globals().set("sweets", sweets)?;
    execute_chunk(&lua, path, bytes)
}

fn prepare(
    first_path: &Path,
    sources: Option<Rc<RefCell<SourceLoader>>>,
    backend: crate::ConfigBackend,
) -> Result<(Lua, Rc<RefCell<Candidate>>), ConfigError> {
    let lua = sandbox().map_err(|error| invalid(first_path, error))?;
    let candidate = Rc::new(RefCell::new(Candidate {
        config: Config::default_for(backend),
        layer: ConfigLayer::User,
        sources: sources.clone(),
        ..Candidate::default()
    }));
    install_api(&lua, Rc::clone(&candidate), sources)
        .map_err(|error| invalid(first_path, error))?;
    Ok((lua, candidate))
}

fn sandbox() -> mlua::Result<Lua> {
    let libraries = StdLib::TABLE | StdLib::STRING | StdLib::UTF8 | StdLib::MATH;
    let lua = Lua::new_with(libraries, LuaOptions::default())?;
    lua.set_memory_limit(limits::MEMORY_BYTES)?;
    constrain_base_library(&lua)?;
    limits::install(&lua)?;
    reject_unknown_global_reads(&lua)?;
    Ok(lua)
}

fn finish_candidate<'a>(
    candidate: &Rc<RefCell<Candidate>>,
    backend: crate::ConfigBackend,
    layer_path: impl Fn(usize) -> &'a Path,
) -> Result<Config, ConfigError> {
    let refused = |(origin, error): (Origin, String)| {
        let root = layer_path(origin.layer);
        match origin.source {
            Some((source, line)) if Path::new(&source) != root => {
                error_with_root(ConfigErrorKind::Invalid, root, Path::new(&source), error)
                    .at_line(line)
            }
            Some((_, line)) => invalid(root, error).at_line(line),
            None => invalid(root, error),
        }
    };
    let mut candidate = candidate.borrow_mut();
    let builder = std::mem::take(&mut candidate.binding_builder);
    let (bindings, modes) = builder
        .finish(candidate.config.general().effective_mod_key(backend))
        .map_err(refused)?;
    candidate.config.set_bindings(bindings);
    candidate.config.set_binding_modes(modes);
    let switch_bindings = std::mem::take(&mut candidate.switch_binding_builder);
    candidate
        .config
        .set_switch_bindings(switch_bindings.finish());
    let input = std::mem::take(&mut candidate.input_builder);
    candidate.config.set_input(input.finish());
    let gestures = std::mem::take(&mut candidate.gesture_builder);
    let mod_key = candidate.config.general().effective_mod_key(backend);
    let gestures = gestures
        .finish(mod_key, |name| candidate.config.binding_mode_index(name))
        .map_err(refused)?;
    candidate.config.set_gestures(gestures);
    let corners = std::mem::take(&mut candidate.hot_corner_builder);
    let corners = corners
        .finish(|name| candidate.config.binding_mode_index(name))
        .map_err(refused)?;
    candidate.config.set_hot_corners(corners);
    let session = std::mem::take(&mut candidate.session_builder);
    let (environment, startup_commands) = session.finish();
    candidate.config.set_session(environment, startup_commands);
    let output = std::mem::take(&mut candidate.output_builder);
    output.validate_positions().map_err(refused)?;
    let (monitor_rules, workspace_rules) = output.finish();
    candidate
        .config
        .set_output_rules(monitor_rules, workspace_rules);
    let rules = std::mem::take(&mut candidate.rule_builder);
    candidate.config.set_window_rules(rules.finish());
    let layer_rules = std::mem::take(&mut candidate.layer_rule_builder);
    candidate.config.set_layer_rules(layer_rules.finish());
    let permissions = std::mem::take(&mut candidate.permission_builder);
    candidate
        .config
        .permissions_mut()
        .set_rules(permissions.finish());
    Ok(candidate.config.clone())
}

fn constrain_base_library(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    for name in [
        "collectgarbage",
        "dofile",
        "load",
        "loadfile",
        "pcall",
        "print",
        "require",
        "xpcall",
    ] {
        globals.set(name, Value::Nil)?;
    }
    Ok(())
}

fn reject_unknown_global_reads(lua: &Lua) -> mlua::Result<()> {
    let metatable = lua.create_table()?;
    metatable.set(
        "__index",
        lua.create_function(|_, (_globals, key): (Table, Value)| {
            let Value::String(name) = key else {
                return Err(schema_error("configuration globals must use string names"));
            };
            Err::<Value, _>(schema_error(format!(
                "unknown global `{}`; use a declared variable, `true` or `false`, or a quoted string",
                name.display()
            )))
        })?,
    )?;
    metatable.set("__metatable", "protected Sweets configuration environment")?;
    lua.globals().set_metatable(Some(metatable))
}

fn install_api(
    lua: &Lua,
    candidate: Rc<RefCell<Candidate>>,
    sources: Option<Rc<RefCell<SourceLoader>>>,
) -> mlua::Result<()> {
    let sweets = lua.create_table()?;

    crate::include::lua::install(lua, &sweets, sources)?;
    let general = Rc::clone(&candidate);
    sweets.set(
        "general",
        lua.create_function(move |_, table: Table| {
            let mut candidate = general.borrow_mut();
            reject_duplicate(candidate.general_seen, "general")?;
            candidate.general_seen = true;
            parse_general(table, &mut candidate.config)
        })?,
    )?;

    let native = Rc::clone(&candidate);
    sweets.set(
        "native",
        lua.create_function(move |_, table: Table| {
            let mut candidate = native.borrow_mut();
            reject_duplicate(candidate.native_seen, "native")?;
            candidate.native_seen = true;
            parse_native(table, &mut candidate.config)
        })?,
    )?;

    let layout = Rc::clone(&candidate);
    sweets.set(
        "layout",
        lua.create_function(move |_, table: Table| {
            let mut candidate = layout.borrow_mut();
            reject_duplicate(candidate.layout_seen, "layout")?;
            candidate.layout_seen = true;
            parse_layout(table, &mut candidate.config)
        })?,
    )?;

    let xwayland = Rc::clone(&candidate);
    sweets.set(
        "xwayland",
        lua.create_function(move |_, table: Table| {
            let mut candidate = xwayland.borrow_mut();
            reject_duplicate(candidate.xwayland_seen, "xwayland")?;
            candidate.xwayland_seen = true;
            parse_xwayland(table, &mut candidate.config)
        })?,
    )?;

    let keyboard = Rc::clone(&candidate);
    sweets.set(
        "keyboard",
        lua.create_function(move |_, table: Table| {
            let mut candidate = keyboard.borrow_mut();
            reject_duplicate(candidate.keyboard_seen, "keyboard")?;
            candidate.keyboard_seen = true;
            parse_keyboard(table, &mut candidate.config)
        })?,
    )?;

    crate::gaps::lua::install(lua, &sweets, Rc::clone(&candidate), SettingFields::All)?;
    crate::border::lua::install(lua, &sweets, Rc::clone(&candidate), SettingFields::All)?;
    crate::blur::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::shadow::lua::install(lua, &sweets, Rc::clone(&candidate), SettingFields::All)?;
    crate::animation::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::layout_style::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::window::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::notify::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::binding::indicator::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::binding::overlay::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::overview::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::recent_windows::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::special::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::scratchpad::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::tabs::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::scrolling::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::cursor::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::pointer::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::input::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::gesture::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::hot_corner::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::binding::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::switch::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::session::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::rule::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::layer_rule::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::permission::lua::install(lua, &sweets, Rc::clone(&candidate))?;
    crate::output::lua::install(lua, &sweets, candidate)?;
    lua.globals().set("sweets", sweets)
}

fn parse_xwayland(table: Table, config: &mut Config) -> mlua::Result<()> {
    let mut enabled = config.xwayland().enabled();
    let mut primary_output = config.xwayland().primary_output().cloned();
    for_each_field(table, "xwayland", |key, value| match key.as_str() {
        "enabled" => {
            enabled = boolean_value(value, "xwayland.enabled")?;
            Ok(())
        }
        "primary_output" => {
            primary_output = match value {
                Value::Boolean(false) => None,
                value => Some(crate::output::lua::parse_selector(value)?),
            };
            Ok(())
        }
        _ => Err(unknown_field("xwayland", &key)),
    })?;
    config.set_xwayland(crate::XWaylandConfig::new(enabled, primary_output));
    Ok(())
}

fn parse_native(table: Table, config: &mut Config) -> mlua::Result<()> {
    for_each_field(table, "native", |key, value| match key.as_str() {
        "disable_cursor_plane" => {
            let disabled = boolean_value(value, "native.disable_cursor_plane")?;
            config.native_mut().set_disable_cursor_plane(disabled);
            Ok(())
        }
        "disable_direct_scanout" => {
            let disabled = boolean_value(value, "native.disable_direct_scanout")?;
            config.native_mut().set_disable_direct_scanout(disabled);
            Ok(())
        }
        _ => Err(unknown_field("native", &key)),
    })
}

fn parse_general(table: Table, config: &mut Config) -> mlua::Result<()> {
    for_each_field(table, "general", |key, value| match key.as_str() {
        "icon_theme" => {
            let theme = if matches!(value, Value::Boolean(false)) {
                None
            } else {
                let name = string_value(value, "general.icon_theme")?;
                if name.is_empty()
                    || name.len() > 128
                    || !name.is_ascii()
                    || name.contains("..")
                    || name.chars().any(|c| {
                        c.is_ascii_whitespace()
                            || c.is_ascii_control()
                            || matches!(c, '/' | '\\' | ',')
                    })
                {
                    return Err(schema_error(
                        "general.icon_theme must be a theme name without paths, spaces or commas, or false",
                    ));
                }
                Some(name)
            };
            config.general_mut().set_icon_theme(theme);
            Ok(())
        }
        "background" => {
            config
                .general_mut()
                .set_background(crate::background::lua::parse(value, "general.background")?);
            Ok(())
        }
        "background_artwork" => {
            config
                .general_mut()
                .set_background_artwork(crate::background::artwork::lua::parse(value)?);
            Ok(())
        }
        "mod_key" => {
            let text = string_value(value, "general.mod_key")?;
            let mod_key = crate::ModKey::parse(&text)
                .ok_or_else(|| schema_error("general.mod_key must be SUPER or ALT"))?;
            config.general_mut().set_mod_key(mod_key);
            Ok(())
        }
        "mod_key_nested" => {
            let text = string_value(value, "general.mod_key_nested")?;
            let mod_key = crate::ModKey::parse(&text)
                .ok_or_else(|| schema_error("general.mod_key_nested must be SUPER or ALT"))?;
            config.general_mut().set_mod_key_nested(mod_key);
            Ok(())
        }
        "workspace_mode" => {
            let text = string_value(value, "general.workspace_mode")?;
            let mode = crate::WorkspaceMode::parse(&text).ok_or_else(|| {
                schema_error("general.workspace_mode must be shared or per_monitor")
            })?;
            config.general_mut().set_workspace_mode(mode);
            Ok(())
        }
        "workspace_shown_elsewhere" => {
            let text = string_value(value, "general.workspace_shown_elsewhere")?;
            let policy = crate::WorkspaceShownElsewhere::parse(&text).ok_or_else(|| {
                schema_error("general.workspace_shown_elsewhere must be select or swap")
            })?;
            config.general_mut().set_workspace_shown_elsewhere(policy);
            Ok(())
        }
        "workspace_count" => {
            let count = integer_value(
                value,
                "general.workspace_count",
                1,
                i32::from(crate::WORKSPACE_COUNT_MAX),
            )?;
            config.general_mut().set_workspace_count(count as u8);
            Ok(())
        }
        "workspace_move_follow" => {
            let follow = boolean_value(value, "general.workspace_move_follow")?;
            config.general_mut().set_workspace_move_follow(follow);
            Ok(())
        }
        "workspace_back_and_forth" => {
            let enabled = boolean_value(value, "general.workspace_back_and_forth")?;
            config.general_mut().set_workspace_back_and_forth(enabled);
            Ok(())
        }
        "workspace_wrap" => {
            let enabled = boolean_value(value, "general.workspace_wrap")?;
            config.general_mut().set_workspace_wrap(enabled);
            Ok(())
        }
        "workspace_skip_empty" => {
            let enabled = boolean_value(value, "general.workspace_skip_empty")?;
            config.general_mut().set_workspace_skip_empty(enabled);
            Ok(())
        }
        "primary_selection" => {
            let enabled = boolean_value(value, "general.primary_selection")?;
            config.general_mut().set_primary_selection(enabled);
            Ok(())
        }
        "focus_cross_monitor" => {
            let enabled = boolean_value(value, "general.focus_cross_monitor")?;
            config.general_mut().set_focus_cross_monitor(enabled);
            Ok(())
        }
        "focus_direction_only_overlap" => {
            let enabled = boolean_value(value, "general.focus_direction_only_overlap")?;
            config
                .general_mut()
                .set_focus_direction_only_overlap(enabled);
            Ok(())
        }
        "exit_cover_on_open" => {
            let Value::Table(table) = value else {
                return Err(schema_error("general.exit_cover_on_open must be a table"));
            };
            let policy = config.general_mut().exit_cover_on_open_mut();
            for_each_field(table, "general.exit_cover_on_open", |key, value| {
                match key.as_str() {
                    "maximized" => {
                        policy.maximized =
                            boolean_value(value, "general.exit_cover_on_open.maximized")?;
                    }
                    "fullscreen" => {
                        policy.fullscreen =
                            boolean_value(value, "general.exit_cover_on_open.fullscreen")?;
                    }
                    _ => return Err(unknown_field("general.exit_cover_on_open", &key)),
                }
                Ok(())
            })
        }
        "move_cross_monitor" => {
            let enabled = boolean_value(value, "general.move_cross_monitor")?;
            config.general_mut().set_move_cross_monitor(enabled);
            Ok(())
        }
        "drag_toggle_floating" => {
            let enabled = boolean_value(value, "general.drag_toggle_floating")?;
            config.general_mut().set_drag_toggle_floating(enabled);
            Ok(())
        }
        "drag_center_cursor" => {
            let enabled = boolean_value(value, "general.drag_center_cursor")?;
            config.general_mut().set_drag_center_cursor(enabled);
            Ok(())
        }
        "snap" => {
            let snap = crate::snap::lua::snap_value(value, "general.snap")?;
            config.general_mut().set_snap(snap);
            Ok(())
        }
        "resize_on_border" => {
            let enabled = boolean_value(value, "general.resize_on_border")?;
            config
                .general_mut()
                .border_resize_mut()
                .set_enabled(enabled);
            Ok(())
        }
        "resize_border_grab" => {
            let grab = integer_value(
                value,
                "general.resize_border_grab",
                0,
                i32::from(crate::BorderResize::GRAB_MAX),
            )?;
            config
                .general_mut()
                .border_resize_mut()
                .set_grab(grab as u16);
            Ok(())
        }
        "insert_hint" => {
            let paint = match value {
                Value::Boolean(false) => None,
                Value::Boolean(true) => {
                    return Err(schema_error(
                        "general.insert_hint must be a colour, a gradient table, or false",
                    ));
                }
                value => Some(crate::border::lua::parse_paint(
                    value,
                    "general.insert_hint",
                )?),
            };
            config.general_mut().set_insert_hint(paint);
            Ok(())
        }
        "render_unfocused_fps" => {
            let fps = integer_value(
                value,
                "general.render_unfocused_fps",
                i32::from(crate::RenderUnfocusedFps::MIN),
                i32::from(crate::RenderUnfocusedFps::MAX),
            )?;
            let fps = u8::try_from(fps)
                .ok()
                .and_then(crate::RenderUnfocusedFps::new)
                .ok_or_else(|| {
                    schema_error(format!(
                        "general.render_unfocused_fps must be between {} and {}",
                        crate::RenderUnfocusedFps::MIN,
                        crate::RenderUnfocusedFps::MAX
                    ))
                })?;
            config.general_mut().set_render_unfocused_fps(fps);
            Ok(())
        }
        "lid_switch" => {
            let text = string_value(value, "general.lid_switch")?;
            let lid_switch = crate::LidSwitch::parse(&text)
                .ok_or_else(|| schema_error("general.lid_switch must be disable_panel or none"))?;
            config.general_mut().set_lid_switch(lid_switch);
            Ok(())
        }
        "power_key" => {
            let text = string_value(value, "general.power_key")?;
            let power_key = crate::PowerKey::parse(&text)
                .ok_or_else(|| schema_error("general.power_key must be system or compositor"))?;
            config.general_mut().set_power_key(power_key);
            Ok(())
        }
        "lock_restart" => {
            let command = crate::binding::lua::parse_direct_command(value, "general.lock_restart")?;
            config.general_mut().set_lock_restart(command);
            Ok(())
        }
        "quit_timeout" => {
            let seconds = integer_value(
                value,
                "general.quit_timeout",
                1,
                i32::from(crate::QUIT_TIMEOUT_MAX_SECS),
            )?;
            config.general_mut().set_quit_timeout(seconds as u16);
            Ok(())
        }
        "spawn_origin_placement" => {
            let enabled = boolean_value(value, "general.spawn_origin_placement")?;
            config.general_mut().spawn_origin_mut().set_enabled(enabled);
            Ok(())
        }
        "spawn_origin_timeout" => {
            let seconds = integer_value(
                value,
                "general.spawn_origin_timeout",
                i32::from(crate::SpawnOrigin::TIMEOUT_MIN),
                i32::from(crate::SpawnOrigin::TIMEOUT_MAX),
            )?;
            config
                .general_mut()
                .spawn_origin_mut()
                .set_timeout_seconds(seconds as u16);
            Ok(())
        }
        _ => Err(unknown_field("general", &key)),
    })
}

pub(crate) fn master_percent_value(value: Value, field: &str) -> mlua::Result<u8> {
    Ok(integer_value(value, field, 10, 90)? as u8)
}

pub(crate) fn master_count_value(value: Value, field: &str) -> mlua::Result<crate::MasterCount> {
    let count = integer_value(
        value,
        field,
        i32::from(crate::MasterCount::MIN),
        i32::from(crate::MasterCount::MAX),
    )?;
    crate::MasterCount::new(count as u8)
        .ok_or_else(|| schema_error(format!("{field} is outside its accepted range")))
}

pub(crate) fn master_position_value(
    value: Value,
    field: &str,
) -> mlua::Result<crate::MasterPosition> {
    crate::MasterPosition::parse(&string_value(value, field)?)
        .ok_or_else(|| schema_error(format!("{field} must be left, right, top, bottom, or auto")))
}

pub(crate) fn strip_direction_value(
    value: Value,
    field: &str,
) -> mlua::Result<crate::StripDirectionPreference> {
    crate::StripDirectionPreference::parse(&string_value(value, field)?)
        .ok_or_else(|| schema_error(format!("{field} must be right, left, down, up, or auto")))
}

fn parse_layout(table: Table, config: &mut Config) -> mlua::Result<()> {
    for_each_field(table, "layout", |key, value| match key.as_str() {
        "default" => {
            let text = string_value(value, "layout.default")?;
            let layout = crate::LayoutKind::parse(&text).ok_or_else(|| {
                schema_error(
                    "layout.default must be tile, monocle, centered, grid, columns, deck, dwindle, or scrolling",
                )
            })?;
            config.layout_mut().set_default(layout);
            Ok(())
        }
        "maximize" => {
            let mode = match string_value(value, "layout.maximize")?.as_str() {
                "gaps" => crate::MaximizeMode::Gaps,
                "edges" => crate::MaximizeMode::Edges,
                _ => return Err(schema_error("layout.maximize must be gaps or edges")),
            };
            config.layout_mut().set_maximize(mode);
            Ok(())
        }
        "master" => {
            config
                .layout_mut()
                .set_master_percent(master_percent_value(value, "layout.master")?);
            Ok(())
        }
        "master_count" => {
            config
                .layout_mut()
                .set_master_count(master_count_value(value, "layout.master_count")?);
            Ok(())
        }
        "center_when_single_stack" => {
            let enabled = boolean_value(value, "layout.center_when_single_stack")?;
            config.layout_mut().set_center_when_single_stack(enabled);
            Ok(())
        }
        "master_position" => {
            config
                .layout_mut()
                .set_master_position(master_position_value(value, "layout.master_position")?);
            Ok(())
        }
        "new_window" => {
            let text = string_value(value, "layout.new_window")?;
            let placement = crate::NewWindowPlacement::parse(&text).ok_or_else(|| {
                schema_error("layout.new_window must be master, stack, stack_top, or after_focused")
            })?;
            config.layout_mut().set_new_window(placement);
            Ok(())
        }
        "reorder_ratio" => {
            let ratio = number_value(value, "layout.reorder_ratio")?;
            let ratio = crate::ReorderRatio::new(ratio).ok_or_else(|| {
                schema_error("layout.reorder_ratio must be finite and between 0.1 and 0.9")
            })?;
            config.layout_mut().set_reorder_ratio(ratio);
            Ok(())
        }
        "floating_placement" => {
            let text = string_value(value, "layout.floating_placement")?;
            let placement = crate::FloatingPlacement::parse(&text).ok_or_else(|| {
                schema_error("layout.floating_placement must be center or cascade")
            })?;
            config.layout_mut().set_floating_placement(placement);
            Ok(())
        }
        "floating_step" => {
            let step = integer_value(
                value,
                "layout.floating_step",
                crate::FLOATING_STEP_MIN,
                crate::FLOATING_STEP_MAX,
            )?;
            let step = u16::try_from(step)
                .map_err(|_| schema_error("layout.floating_step is outside its accepted range"))?;
            config.layout_mut().set_floating_step(step);
            Ok(())
        }
        "gaps_step" => {
            let step = integer_value(
                value,
                "layout.gaps_step",
                crate::GAPS_STEP_MIN,
                crate::GAPS_STEP_MAX,
            )?;
            let step = u16::try_from(step)
                .map_err(|_| schema_error("layout.gaps_step is outside its accepted range"))?;
            config.layout_mut().set_gaps_step(step);
            Ok(())
        }
        "cycle" => {
            let cycle = layout_cycle_value(value)?;
            config.layout_mut().set_cycle(cycle);
            Ok(())
        }
        "struts" => {
            let struts = crate::edges::edges_value(value, "layout.struts")?;
            config.layout_mut().set_struts(struts);
            Ok(())
        }
        _ => Err(unknown_field("layout", &key)),
    })
}

fn layout_cycle_value(value: Value) -> mlua::Result<Vec<crate::LayoutKind>> {
    let Value::Table(table) = value else {
        return Err(schema_error(format!(
            "layout.cycle must be an array of layout names, got {}",
            value.type_name()
        )));
    };
    let mut entries = [None; crate::LayoutKind::ALL.len()];
    let mut count = 0usize;
    table.for_each::<Value, Value>(|key, value| {
        let Value::Integer(index) = key else {
            return Err(schema_error(
                "layout.cycle must be an array of layout names",
            ));
        };
        let index = usize::try_from(index)
            .ok()
            .and_then(|index| index.checked_sub(1))
            .filter(|index| *index < entries.len())
            .ok_or_else(|| {
                schema_error(format!(
                    "layout.cycle may contain at most {} layouts",
                    entries.len()
                ))
            })?;
        let name = string_value(value, "layout.cycle entry")?;
        let layout = crate::LayoutKind::parse(&name)
            .ok_or_else(|| schema_error(format!("unknown layout `{name}` in layout.cycle")))?;
        if entries.contains(&Some(layout)) {
            return Err(schema_error(format!(
                "duplicate layout `{name}` in layout.cycle"
            )));
        }
        entries[index] = Some(layout);
        count += 1;
        Ok(())
    })?;
    if count == 0 {
        return Err(schema_error("layout.cycle must list at least one layout"));
    }
    entries
        .into_iter()
        .take(count)
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| schema_error("layout.cycle must be a contiguous array starting at 1"))
}

fn parse_keyboard(table: Table, config: &mut Config) -> mlua::Result<()> {
    for_each_field(table, "keyboard", |key, value| match key.as_str() {
        "rules" => set_keyboard_string(value, "keyboard.rules", |text| {
            config.keyboard_mut().set_rules(text);
        }),
        "model" => set_keyboard_string(value, "keyboard.model", |text| {
            config.keyboard_mut().set_model(text);
        }),
        "layout" => set_keyboard_string(value, "keyboard.layout", |text| {
            config.keyboard_mut().set_layout(text);
        }),
        "variant" => set_keyboard_string(value, "keyboard.variant", |text| {
            config.keyboard_mut().set_variant(text);
        }),
        "options" => set_keyboard_string(value, "keyboard.options", |text| {
            config.keyboard_mut().set_options(text);
        }),
        "track_layout" => {
            let value = string_value(value, "keyboard.track_layout")?;
            let tracking = match value.as_str() {
                "global" => crate::KeyboardTrackLayout::Global,
                "window" => crate::KeyboardTrackLayout::Window,
                _ => {
                    return Err(schema_error(
                        "keyboard.track_layout must be `global` or `window`",
                    ));
                }
            };
            config.keyboard_mut().set_track_layout(tracking);
            Ok(())
        }
        "repeat_delay" => {
            let value = integer_value(value, "keyboard.repeat_delay", 0, 5_000)?;
            config.keyboard_mut().set_repeat_delay(value);
            Ok(())
        }
        "repeat_rate" => {
            let value = integer_value(value, "keyboard.repeat_rate", 0, 100)?;
            config.keyboard_mut().set_repeat_rate(value);
            Ok(())
        }
        "numlock" => {
            let value = boolean_value(value, "keyboard.numlock")?;
            config.keyboard_mut().set_numlock(value);
            Ok(())
        }
        _ => Err(unknown_field("keyboard", &key)),
    })
}

pub(crate) fn for_each_field(
    table: Table,
    section: &str,
    mut visit: impl FnMut(String, Value) -> mlua::Result<()>,
) -> mlua::Result<()> {
    let mut field_count = 0;
    table.for_each::<Value, Value>(|key, value| {
        field_count += 1;
        if field_count > TABLE_FIELD_LIMIT {
            return Err(schema_error(format!(
                "{section} exceeds the {TABLE_FIELD_LIMIT}-field limit"
            )));
        }
        let key = string_value(key, &format!("{section} field name"))?;
        visit(key, value)
    })
}

fn set_keyboard_string(value: Value, field: &str, set: impl FnOnce(String)) -> mlua::Result<()> {
    set(string_value(value, field)?);
    Ok(())
}

pub(crate) fn string_value(value: Value, field: &str) -> mlua::Result<String> {
    let Value::String(value) = value else {
        return Err(schema_error(format!(
            "{field} must be a string, got {}",
            value.type_name()
        )));
    };
    let bytes = value.as_bytes();
    if bytes.len() > STRING_LIMIT_BYTES {
        return Err(schema_error(format!(
            "{field} exceeds the {STRING_LIMIT_BYTES}-byte limit"
        )));
    }
    if bytes.contains(&0) {
        return Err(schema_error(format!("{field} must not contain NUL")));
    }
    std::str::from_utf8(&bytes)
        .map(str::to_owned)
        .map_err(|_| schema_error(format!("{field} must be valid UTF-8")))
}

pub(crate) fn integer_value(value: Value, field: &str, min: i32, max: i32) -> mlua::Result<i32> {
    let Value::Integer(value) = value else {
        return Err(schema_error(format!(
            "{field} must be an integer, got {}",
            value.type_name()
        )));
    };
    let value = i32::try_from(value)
        .map_err(|_| schema_error(format!("{field} is outside {min}..={max}")))?;
    if !(min..=max).contains(&value) {
        return Err(schema_error(format!(
            "{field} must be between {min} and {max}"
        )));
    }
    Ok(value)
}

pub(crate) fn parse_color(value: &str) -> Option<Rgba> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 && hex.len() != 8 {
        return None;
    }
    let red = parse_channel(hex, 0)?;
    let green = parse_channel(hex, 2)?;
    let blue = parse_channel(hex, 4)?;
    let alpha = if hex.len() == 8 {
        parse_channel(hex, 6)?
    } else {
        255
    };
    Some(Rgba::new(red, green, blue, alpha))
}

fn parse_channel(hex: &str, offset: usize) -> Option<u8> {
    u8::from_str_radix(hex.get(offset..offset + 2)?, 16).ok()
}

pub(crate) fn boolean_value(value: Value, field: &str) -> mlua::Result<bool> {
    let Value::Boolean(value) = value else {
        return Err(schema_error(format!(
            "{field} must be a boolean, got {}",
            value.type_name()
        )));
    };
    Ok(value)
}

pub(crate) fn number_value(value: Value, field: &str) -> mlua::Result<f64> {
    match value {
        Value::Integer(value) => Ok(value as f64),
        Value::Number(value) => Ok(value),
        value => Err(schema_error(format!(
            "{field} must be a number, got {}",
            value.type_name()
        ))),
    }
}

fn reject_duplicate(seen: bool, section: &str) -> mlua::Result<()> {
    if seen {
        return Err(schema_error(format!(
            "sweets.{section} may be declared only once"
        )));
    }
    Ok(())
}

fn unknown_field(section: &str, field: &str) -> LuaError {
    schema_error(format!("unknown {section} field `{field}`"))
}

pub(crate) fn schema_error(message: impl Into<String>) -> LuaError {
    LuaError::RuntimeError(message.into())
}

fn invalid(path: &Path, error: impl std::fmt::Display) -> ConfigError {
    ConfigError::new(ConfigErrorKind::Invalid, Some(path.to_path_buf()), error)
}

fn error_with_root(
    kind: ConfigErrorKind,
    root: &Path,
    path: &Path,
    error: impl std::fmt::Display,
) -> ConfigError {
    ConfigError::with_root(kind, Some(path.to_path_buf()), root, error)
}

fn source_error(path: &Path, error: impl std::fmt::Display) -> ConfigError {
    let detail = error.to_string();
    let kind = if detail.contains("byte per-file limit") || detail.contains("byte aggregate limit")
    {
        ConfigErrorKind::SourceTooLarge
    } else {
        ConfigErrorKind::Invalid
    };
    ConfigError::new(kind, Some(path.to_path_buf()), detail)
}
