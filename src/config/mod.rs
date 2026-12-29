use std::path::PathBuf;

use sweets_config::{Config, ConfigError, ConfigOrigin, ConfigSourceGraph, SettingsMetadata};

use crate::rendering::animation_shader::AnimationShaderError;

pub(crate) mod artwork;
pub(crate) mod init;
pub(crate) mod keymap;
mod settings;
mod watch;
mod worker;

pub(crate) use settings::{ipc_gradient_space, ipc_gradient_span};
pub(crate) use watch::{ConfigWatchEvent, ConfigWatcher};
pub(crate) use worker::{ReloadResult, ReloadWorker};

pub(crate) struct StartupConfig {
    config: Config,
    settings: SettingsMetadata,
    artwork: Option<artwork::Artwork>,
    path: PathBuf,
    origin: ActiveConfigOrigin,
    error: Option<ConfigError>,
    watch_paths: Vec<PathBuf>,
    retry_paths: Vec<PathBuf>,
    source_graph: ConfigSourceGraph,
}

impl StartupConfig {
    pub(crate) fn loaded(
        load: sweets_config::ConfigLoad,
        backend: sweets_config::ConfigBackend,
    ) -> Self {
        let path = load.path().to_path_buf();
        let origin = ActiveConfigOrigin::from(load.origin());
        let mut watch_paths = load.watch_paths().to_vec();
        let retry_paths = load.source_graph().retry_paths();
        let source_graph = load.source_graph().clone();
        let settings = load.settings_metadata().clone();
        let config = load.into_config();
        let artwork = match artwork::load(&config, &path, &mut watch_paths) {
            Ok(artwork) => artwork,
            Err(error) => {
                tracing::warn!(%error, "background artwork rejected; using safe configuration defaults");
                return Self::fallback(error, watch_paths, retry_paths, source_graph, backend);
            }
        };
        Self {
            config,
            settings,
            artwork,
            path,
            origin,
            error: None,
            watch_paths,
            retry_paths,
            source_graph,
        }
    }

    pub(crate) fn fallback(
        error: ConfigError,
        watch_paths: Vec<PathBuf>,
        retry_paths: Vec<PathBuf>,
        source_graph: ConfigSourceGraph,
        backend: sweets_config::ConfigBackend,
    ) -> Self {
        let path = sweets_config::resolve_user_path().unwrap_or_default();
        let config = Config::default_for(backend);
        let artwork = artwork::load(&config, &path, &mut Vec::new()).unwrap_or_else(|error| {
            tracing::warn!(%error, "built-in background artwork is unavailable");
            None
        });
        Self {
            config,
            settings: SettingsMetadata::default(),
            artwork,
            path,
            origin: ActiveConfigOrigin::ErrorDefaults,
            error: Some(error),
            watch_paths,
            retry_paths,
            source_graph,
        }
    }

    pub(crate) fn config(&self) -> &Config {
        &self.config
    }

    pub(crate) fn artwork(&self) -> &Option<artwork::Artwork> {
        &self.artwork
    }

    pub(crate) fn watch_paths(&self) -> &[PathBuf] {
        &self.watch_paths
    }

    pub(crate) fn retry_paths(&self) -> &[PathBuf] {
        &self.retry_paths
    }

    pub(crate) fn source_graph(&self) -> &ConfigSourceGraph {
        &self.source_graph
    }

    pub(crate) fn error(&self) -> Option<&ConfigError> {
        self.error.as_ref()
    }
}

pub(crate) struct ActiveConfig {
    current: Config,
    settings: SettingsMetadata,
    artwork: Option<artwork::Artwork>,
    latest_requested: u64,
    completed_generation: u64,
    accepted_generation: Option<u64>,
    path: PathBuf,
    origin: ActiveConfigOrigin,
    last_error: Option<String>,
    /// the accepted config names this shader, but it draws a fade
    shader_failure: Option<AnimationShaderError>,
    window_rules_changed: bool,
    visible_desktop_changed: bool,
    active_watch_paths: Vec<PathBuf>,
    failed_watch_paths: Vec<PathBuf>,
    source_graph: ConfigSourceGraph,
    failed_source_graph: ConfigSourceGraph,
}

impl ActiveConfig {
    #[cfg(test)]
    pub(crate) fn new(current: Config) -> Self {
        Self {
            current,
            settings: SettingsMetadata::default(),
            artwork: None,
            latest_requested: 0,
            completed_generation: 0,
            accepted_generation: Some(0),
            path: sweets_config::resolve_user_path().unwrap_or_default(),
            origin: ActiveConfigOrigin::MissingDefaults,
            last_error: None,
            shader_failure: None,
            window_rules_changed: false,
            visible_desktop_changed: false,
            active_watch_paths: sweets_config::resolve_watch_paths().unwrap_or_default(),
            failed_watch_paths: Vec::new(),
            source_graph: ConfigSourceGraph::default(),
            failed_source_graph: ConfigSourceGraph::default(),
        }
    }

    pub(crate) fn from_startup(
        startup: &StartupConfig,
        shader_failure: Option<AnimationShaderError>,
    ) -> Self {
        Self {
            current: startup.config.clone(),
            settings: startup.settings.clone(),
            artwork: startup.artwork.clone(),
            latest_requested: 0,
            completed_generation: 0,
            accepted_generation: startup.error.is_none().then_some(0),
            path: startup.path.clone(),
            origin: startup.origin,
            last_error: startup.error.as_ref().map(ToString::to_string),
            shader_failure,
            window_rules_changed: false,
            visible_desktop_changed: false,
            active_watch_paths: startup.watch_paths.clone(),
            failed_watch_paths: Vec::new(),
            source_graph: if startup.error.is_none() {
                startup.source_graph.clone()
            } else {
                ConfigSourceGraph::default()
            },
            failed_source_graph: if startup.error.is_some() {
                startup.source_graph.clone()
            } else {
                ConfigSourceGraph::default()
            },
        }
    }

    pub(crate) fn current(&self) -> &Config {
        &self.current
    }

    pub(crate) fn artwork(&self) -> &Option<artwork::Artwork> {
        &self.artwork
    }

    pub(crate) fn shader_failure(&self) -> Option<&AnimationShaderError> {
        self.shader_failure.as_ref()
    }

    pub(crate) fn set_shader_failure(&mut self, failure: Option<AnimationShaderError>) {
        self.shader_failure = failure;
    }

    pub(crate) fn begin_reload(&mut self) -> u64 {
        self.latest_requested = self.latest_requested.wrapping_add(1).max(1);
        self.latest_requested
    }

    pub(crate) fn latest_requested(&self) -> u64 {
        self.latest_requested
    }

    pub(crate) fn consider(&self, result: ReloadResult) -> ReloadDecision {
        if result.generation != self.latest_requested {
            return ReloadDecision::Stale {
                generation: result.generation,
            };
        }
        match result.outcome {
            Ok(candidate) => ReloadDecision::Candidate {
                generation: result.generation,
                candidate: Box::new(candidate),
            },
            Err(error) => ReloadDecision::Failed {
                generation: result.generation,
                error,
                watch_paths: result.watch_paths,
                retry_paths: result.retry_paths,
                source_graph: result.source_graph,
            },
        }
    }

    pub(crate) fn record_failure(
        &mut self,
        generation: u64,
        error: String,
        watch_paths: Vec<PathBuf>,
        source_graph: ConfigSourceGraph,
    ) {
        self.completed_generation = generation;
        self.last_error = Some(error);
        self.failed_watch_paths = watch_paths;
        self.failed_source_graph = source_graph;
    }

    pub(crate) fn commit_reload(
        &mut self,
        generation: u64,
        candidate: ReloadCandidate,
        window_rules_changed: bool,
        visible_desktop_changed: bool,
    ) {
        self.current = candidate.config;
        self.settings = candidate.settings;
        self.artwork = candidate.artwork;
        self.accepted_generation = Some(generation);
        self.source_graph = candidate.source_graph;
        self.failed_source_graph = ConfigSourceGraph::default();
        self.completed_generation = generation;
        self.path = candidate.path;
        self.origin = ActiveConfigOrigin::from(candidate.origin);
        self.last_error = None;
        self.window_rules_changed = window_rules_changed;
        self.visible_desktop_changed = visible_desktop_changed;
        self.active_watch_paths = candidate.watch_paths;
        self.failed_watch_paths.clear();
    }

    pub(crate) fn watch_paths(&self) -> Vec<PathBuf> {
        let mut paths = self.active_watch_paths.clone();
        for path in &self.failed_watch_paths {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        paths
    }

    pub(crate) fn retry_paths(&self) -> Vec<PathBuf> {
        let mut paths = self.source_graph.retry_paths();
        for path in self.failed_source_graph.retry_paths() {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        paths
    }

    pub(crate) fn latest_source_graph(&self) -> &ConfigSourceGraph {
        if self.last_error.is_some() {
            &self.failed_source_graph
        } else {
            &self.source_graph
        }
    }

    pub(crate) fn ipc_reload_event(&self) -> sweets_ipc::ConfigEvent {
        sweets_ipc::ConfigEvent {
            generation: self.completed_generation,
            reload_pending: self.latest_requested != self.completed_generation,
            failed: self.last_error.is_some(),
        }
    }

    pub(crate) fn ipc_snapshot(
        &self,
        watch: sweets_ipc::ConfigWatchSnapshot,
    ) -> sweets_ipc::ConfigSnapshot {
        sweets_ipc::ConfigSnapshot {
            path: bounded(&self.path.to_string_lossy()),
            origin: self.origin.into(),
            accepted_generation: self.accepted_generation,
            sources: source_snapshots(&self.source_graph),
            sources_truncated: self.source_graph.sources().len() > sweets_ipc::MAX_CONFIG_SOURCES,
            failed_sources: source_snapshots(&self.failed_source_graph),
            failed_sources_truncated: self.failed_source_graph.sources().len()
                > sweets_ipc::MAX_CONFIG_SOURCES,
            watch,
            generation: self.completed_generation,
            reload_pending: self.latest_requested != self.completed_generation,
            last_error: self
                .last_error
                .clone()
                .or_else(|| self.shader_failure.as_ref().map(ToString::to_string))
                .as_deref()
                .map(bounded),
            rule_count: self.current.window_rules().len() as u16,
            window_rules_changed: self.window_rules_changed,
            visible_desktop_changed: self.visible_desktop_changed,
        }
    }
}

#[derive(Clone, Copy)]
enum ActiveConfigOrigin {
    File,
    MissingDefaults,
    ErrorDefaults,
}

impl From<ConfigOrigin> for ActiveConfigOrigin {
    fn from(origin: ConfigOrigin) -> Self {
        match origin {
            ConfigOrigin::File => Self::File,
            ConfigOrigin::MissingDefaults => Self::MissingDefaults,
        }
    }
}

impl From<ActiveConfigOrigin> for sweets_ipc::ConfigOrigin {
    fn from(origin: ActiveConfigOrigin) -> Self {
        match origin {
            ActiveConfigOrigin::File => Self::File,
            ActiveConfigOrigin::MissingDefaults => Self::MissingDefaults,
            ActiveConfigOrigin::ErrorDefaults => Self::ErrorDefaults,
        }
    }
}

fn source_snapshots(graph: &ConfigSourceGraph) -> Vec<sweets_ipc::ConfigSourceSnapshot> {
    graph
        .sources()
        .iter()
        .take(sweets_ipc::MAX_CONFIG_SOURCES)
        .map(|source| {
            let path = source.observed().to_string_lossy();
            let canonical = source.canonical().map(|path| path.to_string_lossy());
            let limit = sweets_ipc::MAX_CONFIG_SOURCE_PATH_BYTES;
            sweets_ipc::ConfigSourceSnapshot {
                path: clipped(&path, limit),
                canonical: canonical.as_deref().map(|path| clipped(path, limit)),
                retry_on_creation: source.retry_on_creation(),
                paths_truncated: path.len() > limit
                    || canonical.as_ref().is_some_and(|path| path.len() > limit),
            }
        })
        .collect()
}

fn bounded(value: &str) -> String {
    clipped(value, sweets_ipc::MAX_STRING_BYTES)
}

fn clipped(value: &str, limit: usize) -> String {
    let mut end = value.len().min(limit);
    while !value.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    value[..end].to_owned()
}

pub(crate) enum ReloadDecision {
    Stale {
        generation: u64,
    },
    Failed {
        generation: u64,
        error: ConfigError,
        watch_paths: Vec<PathBuf>,
        retry_paths: Vec<PathBuf>,
        source_graph: ConfigSourceGraph,
    },
    Candidate {
        generation: u64,
        candidate: Box<ReloadCandidate>,
    },
}

pub(crate) struct ReloadCandidate {
    path: PathBuf,
    origin: ConfigOrigin,
    config: Config,
    settings: SettingsMetadata,
    artwork: Option<artwork::Artwork>,
    watch_paths: Vec<PathBuf>,
    source_graph: ConfigSourceGraph,
}

impl ReloadCandidate {
    pub(crate) fn artwork(&self) -> &Option<artwork::Artwork> {
        &self.artwork
    }

    /// keeps the active artwork when the reload prepared the same picture again
    pub(crate) fn reuse_artwork(&mut self, active: &Option<artwork::Artwork>) {
        if self.artwork == *active {
            self.artwork.clone_from(active);
        }
    }

    pub(crate) fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub(crate) fn source_graph(&self) -> &ConfigSourceGraph {
        &self.source_graph
    }

    pub(crate) fn origin(&self) -> ConfigOrigin {
        self.origin
    }

    pub(crate) fn config(&self) -> &Config {
        &self.config
    }

    pub(crate) fn watch_paths(&self) -> &[PathBuf] {
        &self.watch_paths
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use sweets_config::{ConfigErrorKind, ConfigOrigin, ConfigSourceGraph, SettingsMetadata};

    use super::{ActiveConfig, ReloadCandidate, ReloadDecision, ReloadResult, StartupConfig};

    #[test]
    fn rejected_configuration_keeps_safe_policy_defaults() {
        let error = sweets_config::load_source(
            Path::new("invalid.lua"),
            b"sweets.general({ focus_cross_monitor = 1 })",
        )
        .expect_err("invalid configuration should be rejected");
        let startup = StartupConfig::fallback(
            error,
            Vec::new(),
            Vec::new(),
            ConfigSourceGraph::default(),
            sweets_config::ConfigBackend::Native,
        );

        assert!(
            ActiveConfig::from_startup(&startup, None)
                .ipc_settings()
                .is_none()
        );
        assert!(startup.config().general().focus_cross_monitor());
        assert!(startup.config().general().move_cross_monitor());
        assert!(startup.config().general().drag_center_cursor());
        assert!(startup.config().pointer().focus_follows_mouse());
        assert!(!startup.config().pointer().follow_focus());
        assert!(!startup.config().pointer().hide_when_following());
        assert_eq!(
            startup.config().layout().new_window(),
            sweets_config::NewWindowPlacement::Master
        );
        assert_eq!(startup.config().layout().reorder_ratio().value(), 0.3);
        assert_eq!(
            startup.config().layout().cycle(),
            &sweets_config::LayoutKind::ALL
        );
    }

    #[test]
    fn stale_invalid_and_uncommitted_results_keep_last_valid_config() {
        let mut active = ActiveConfig::new(sweets_config::Config::default());
        let first = active.begin_reload();
        let second = active.begin_reload();
        let changed = candidate("#112233");

        assert!(matches!(
            active.consider(ReloadResult::success(first, changed)),
            ReloadDecision::Stale { generation } if generation == first
        ));
        assert_eq!(
            active
                .current()
                .general()
                .background()
                .clear_color()
                .channels(),
            [6, 8, 10, 255]
        );

        let Err(error) = sweets_config::load_source(Path::new("invalid.lua"), b"sweets.general({")
        else {
            panic!("invalid reload source unexpectedly passed");
        };
        assert_eq!(error.kind(), ConfigErrorKind::Invalid);
        assert!(matches!(
            active.consider(ReloadResult::failure(
                second,
                error,
                Vec::new(),
                Vec::new(),
            )),
            ReloadDecision::Failed { generation, .. } if generation == second
        ));
        assert_eq!(
            active
                .current()
                .general()
                .background()
                .clear_color()
                .channels(),
            [6, 8, 10, 255]
        );

        let third = active.begin_reload();
        let ReloadDecision::Candidate {
            generation,
            candidate: accepted_candidate,
        } = active.consider(ReloadResult::success(third, candidate("#445566")))
        else {
            panic!("current valid candidate should be offered for transition");
        };
        assert_eq!(generation, third);
        assert_eq!(
            active
                .current()
                .general()
                .background()
                .clear_color()
                .channels(),
            [6, 8, 10, 255]
        );
        active.commit_reload(generation, *accepted_candidate, false, false);
        assert_eq!(
            active
                .current()
                .general()
                .background()
                .clear_color()
                .channels(),
            [0x44, 0x55, 0x66, 255]
        );

        let fourth = active.begin_reload();
        let ReloadDecision::Candidate {
            generation,
            candidate: reverted_candidate,
        } = active.consider(ReloadResult::success(fourth, candidate("#06080A")))
        else {
            panic!("a reversal from the last accepted candidate should be offered");
        };
        active.commit_reload(generation, *reverted_candidate, false, false);
        assert_eq!(
            active
                .current()
                .general()
                .background()
                .clear_color()
                .channels(),
            [6, 8, 10, 255]
        );
    }

    #[test]
    fn failed_source_paths_extend_the_last_valid_watch_graph() {
        let mut active = ActiveConfig::new(sweets_config::Config::default());
        let accepted = active.begin_reload();
        let ReloadDecision::Candidate {
            generation,
            candidate,
        } = active.consider(ReloadResult::success(accepted, candidate("#112233")))
        else {
            panic!("valid candidate should be offered");
        };
        active.commit_reload(generation, *candidate, false, false);

        let failed = active.begin_reload();
        let Err(error) = sweets_config::load_source(Path::new("leaf.lua"), b"sweets.general({")
        else {
            panic!("invalid source unexpectedly passed");
        };
        let missing = PathBuf::from("missing-rules.lua");
        let ReloadDecision::Failed {
            generation,
            error,
            watch_paths,
            retry_paths: _,
            source_graph,
        } = active.consider(ReloadResult::failure(
            failed,
            error,
            vec![missing.clone()],
            vec![missing.clone()],
        ))
        else {
            panic!("current invalid candidate should fail");
        };
        active.record_failure(generation, error.to_string(), watch_paths, source_graph);

        let watched = active.watch_paths();
        assert!(watched.contains(&PathBuf::from("candidate.lua")));
        assert!(watched.contains(&missing));
    }

    #[test]
    fn animation_reload_commits_valid_candidates_and_retains_last_valid_on_failure() {
        let initial = sweets_config::load_source(
            Path::new("initial.lua"),
            b"sweets.animations({ enabled = false, window_move = { duration = 220 } })",
        )
        .expect("initial animation config is valid");
        let mut active = ActiveConfig::new(initial);

        let accepted = active.begin_reload();
        let ReloadDecision::Candidate {
            generation,
            candidate,
        } = active.consider(ReloadResult::success(
            accepted,
            animation_candidate(true, 480),
        ))
        else {
            panic!("valid animation candidate should be offered");
        };
        active.commit_reload(generation, *candidate, false, false);
        assert!(active.current().animations().enabled());
        assert_eq!(
            active
                .current()
                .animations()
                .window_move()
                .duration()
                .milliseconds(),
            480
        );

        let rejected = active.begin_reload();
        let error = sweets_config::load_source(
            Path::new("invalid-animation.lua"),
            b"sweets.animations({ window_move = { duration = 5001 } })",
        )
        .expect_err("invalid animation reload must fail");
        let ReloadDecision::Failed {
            generation,
            error,
            watch_paths,
            retry_paths: _,
            source_graph,
        } = active.consider(ReloadResult::failure(
            rejected,
            error,
            Vec::new(),
            Vec::new(),
        ))
        else {
            panic!("invalid animation candidate should be rejected");
        };
        active.record_failure(generation, error.to_string(), watch_paths, source_graph);
        assert!(active.current().animations().enabled());
        assert_eq!(
            active
                .current()
                .animations()
                .window_move()
                .duration()
                .milliseconds(),
            480
        );

        let equivalent = active.begin_reload();
        let mut equivalent_candidate = animation_candidate(true, 480);
        equivalent_candidate.settings.managed_revision = Some("ab".repeat(32));
        let ReloadDecision::Candidate {
            generation,
            candidate,
        } = active.consider(ReloadResult::success(equivalent, equivalent_candidate))
        else {
            panic!("equivalent valid candidate should still be offered");
        };
        active.commit_reload(generation, *candidate, false, false);
        let snapshot = active.ipc_snapshot(super::ConfigWatcher::disabled().ipc_snapshot());
        assert_eq!(snapshot.generation, equivalent);
        assert!(snapshot.last_error.is_none());
        let settings = active.ipc_settings().expect("settings must be accepted");
        assert_eq!(settings.accepted_generation, equivalent);
        assert_eq!(settings.managed_revision, Some("ab".repeat(32)));
    }

    #[test]
    fn an_accepted_reload_keeps_reporting_a_shader_that_still_fails() {
        let mut active = ActiveConfig::new(sweets_config::Config::default());
        active.set_shader_failure(Some(super::AnimationShaderError {
            family: "window_open",
            renderer: "the test renderer".to_owned(),
            path: PathBuf::from("open.glsl"),
        }));
        let generation = active.begin_reload();
        active.commit_reload(generation, candidate("#112233"), false, false);

        let snapshot = active.ipc_snapshot(super::ConfigWatcher::disabled().ipc_snapshot());
        assert_eq!(snapshot.accepted_generation, Some(generation));
        assert!(
            snapshot
                .last_error
                .is_some_and(|error| error.contains("window_open"))
        );
        // the reload itself was accepted, so a client that saved must not see a rejection
        assert!(!active.ipc_reload_event().failed);
    }

    fn candidate(background: &str) -> ReloadCandidate {
        let source = format!("sweets.general({{ background = \"{background}\" }})");
        let config = sweets_config::load_source(Path::new("candidate.lua"), source.as_bytes())
            .unwrap_or_else(|error| panic!("candidate config must load: {error}"));
        ReloadCandidate {
            path: PathBuf::from("candidate.lua"),
            origin: ConfigOrigin::File,
            config,
            settings: SettingsMetadata::default(),
            artwork: None,
            watch_paths: vec![PathBuf::from("candidate.lua")],
            source_graph: ConfigSourceGraph::default(),
        }
    }

    fn animation_candidate(enabled: bool, duration: u16) -> ReloadCandidate {
        let source = format!(
            "sweets.animations({{ enabled = {enabled}, window_move = {{ duration = {duration} }} }})"
        );
        let config = sweets_config::load_source(Path::new("candidate.lua"), source.as_bytes())
            .unwrap_or_else(|error| panic!("animation candidate must load: {error}"));
        ReloadCandidate {
            path: PathBuf::from("candidate.lua"),
            origin: ConfigOrigin::File,
            config,
            settings: SettingsMetadata::default(),
            artwork: None,
            watch_paths: vec![PathBuf::from("candidate.lua")],
            source_graph: ConfigSourceGraph::default(),
        }
    }
}
