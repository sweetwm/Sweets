use std::path::PathBuf;

use sweets_config::{Config, ConfigError, ConfigOrigin};

pub(crate) mod init;
mod watch;
mod worker;

pub(crate) use watch::{ConfigWatchEvent, ConfigWatcher};
pub(crate) use worker::{ReloadResult, ReloadWorker};

pub(crate) struct StartupConfig {
    config: Config,
    path: PathBuf,
    origin: ActiveConfigOrigin,
    error: Option<ConfigError>,
    watch_paths: Vec<PathBuf>,
    retry_paths: Vec<PathBuf>,
}

impl StartupConfig {
    pub(crate) fn loaded(load: sweets_config::ConfigLoad) -> Self {
        let path = load.path().to_path_buf();
        let origin = ActiveConfigOrigin::from(load.origin());
        let watch_paths = load.watch_paths().to_vec();
        let retry_paths = load.source_graph().retry_paths();
        Self {
            config: load.into_config(),
            path,
            origin,
            error: None,
            watch_paths,
            retry_paths,
        }
    }

    pub(crate) fn fallback(
        error: ConfigError,
        watch_paths: Vec<PathBuf>,
        retry_paths: Vec<PathBuf>,
        backend: sweets_config::ConfigBackend,
    ) -> Self {
        let path = sweets_config::resolve_user_path().unwrap_or_default();
        Self {
            config: Config::default_for(backend),
            path,
            origin: ActiveConfigOrigin::ErrorDefaults,
            error: Some(error),
            watch_paths,
            retry_paths,
        }
    }

    pub(crate) fn config(&self) -> &Config {
        &self.config
    }

    pub(crate) fn watch_paths(&self) -> &[PathBuf] {
        &self.watch_paths
    }

    pub(crate) fn retry_paths(&self) -> &[PathBuf] {
        &self.retry_paths
    }

    pub(crate) fn error(&self) -> Option<&ConfigError> {
        self.error.as_ref()
    }
}

pub(crate) struct ActiveConfig {
    current: Config,
    latest_requested: u64,
    completed_generation: u64,
    path: PathBuf,
    origin: ActiveConfigOrigin,
    last_error: Option<String>,
    window_rules_changed: bool,
    visible_desktop_changed: bool,
    active_watch_paths: Vec<PathBuf>,
    failed_watch_paths: Vec<PathBuf>,
}

impl ActiveConfig {
    #[cfg(test)]
    pub(crate) fn new(current: Config) -> Self {
        Self {
            current,
            latest_requested: 0,
            completed_generation: 0,
            path: sweets_config::resolve_user_path().unwrap_or_default(),
            origin: ActiveConfigOrigin::MissingDefaults,
            last_error: None,
            window_rules_changed: false,
            visible_desktop_changed: false,
            active_watch_paths: sweets_config::resolve_watch_paths().unwrap_or_default(),
            failed_watch_paths: Vec::new(),
        }
    }

    pub(crate) fn from_startup(startup: &StartupConfig) -> Self {
        Self {
            current: startup.config.clone(),
            latest_requested: 0,
            completed_generation: 0,
            path: startup.path.clone(),
            origin: startup.origin,
            last_error: startup.error.as_ref().map(ToString::to_string),
            window_rules_changed: false,
            visible_desktop_changed: false,
            active_watch_paths: startup.watch_paths.clone(),
            failed_watch_paths: Vec::new(),
        }
    }

    pub(crate) fn current(&self) -> &Config {
        &self.current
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
            },
        }
    }

    pub(crate) fn record_failure(
        &mut self,
        generation: u64,
        error: String,
        watch_paths: Vec<PathBuf>,
    ) {
        self.completed_generation = generation;
        self.last_error = Some(error);
        self.failed_watch_paths = watch_paths;
    }

    pub(crate) fn commit_reload(
        &mut self,
        generation: u64,
        candidate: ReloadCandidate,
        window_rules_changed: bool,
        visible_desktop_changed: bool,
    ) {
        self.current = candidate.config;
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

    pub(crate) fn ipc_snapshot(&self) -> sweets_ipc::ConfigSnapshot {
        sweets_ipc::ConfigSnapshot {
            path: bounded(&self.path.to_string_lossy()),
            origin: self.origin.into(),
            generation: self.completed_generation,
            reload_pending: self.latest_requested != self.completed_generation,
            last_error: self.last_error.as_deref().map(bounded),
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

fn bounded(value: &str) -> String {
    let mut end = value.len().min(sweets_ipc::MAX_STRING_BYTES);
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
    watch_paths: Vec<PathBuf>,
}

impl ReloadCandidate {
    pub(crate) fn path(&self) -> &std::path::Path {
        &self.path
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

    use sweets_config::{ConfigErrorKind, ConfigOrigin};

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
            sweets_config::ConfigBackend::Native,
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
            active.current().general().background().channels(),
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
            active.current().general().background().channels(),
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
            active.current().general().background().channels(),
            [6, 8, 10, 255]
        );
        active.commit_reload(generation, *accepted_candidate, false, false);
        assert_eq!(
            active.current().general().background().channels(),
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
            active.current().general().background().channels(),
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
        } = active.consider(ReloadResult::failure(
            failed,
            error,
            vec![missing.clone()],
            vec![missing.clone()],
        ))
        else {
            panic!("current invalid candidate should fail");
        };
        active.record_failure(generation, error.to_string(), watch_paths);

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
        } = active.consider(ReloadResult::failure(
            rejected,
            error,
            Vec::new(),
            Vec::new(),
        ))
        else {
            panic!("invalid animation candidate should be rejected");
        };
        active.record_failure(generation, error.to_string(), watch_paths);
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
        let ReloadDecision::Candidate {
            generation,
            candidate,
        } = active.consider(ReloadResult::success(
            equivalent,
            animation_candidate(true, 480),
        ))
        else {
            panic!("equivalent valid candidate should still be offered");
        };
        active.commit_reload(generation, *candidate, false, false);
        assert_eq!(active.ipc_snapshot().generation, equivalent);
        assert!(active.ipc_snapshot().last_error.is_none());
    }

    fn candidate(background: &str) -> ReloadCandidate {
        let source = format!("sweets.general({{ background = \"{background}\" }})");
        let config = sweets_config::load_source(Path::new("candidate.lua"), source.as_bytes())
            .unwrap_or_else(|error| panic!("candidate config must load: {error}"));
        ReloadCandidate {
            path: PathBuf::from("candidate.lua"),
            origin: ConfigOrigin::File,
            config,
            watch_paths: vec![PathBuf::from("candidate.lua")],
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
            watch_paths: vec![PathBuf::from("candidate.lua")],
        }
    }
}
