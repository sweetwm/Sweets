use std::process::ExitCode;

mod animation;
mod backend;
mod capture;
mod cli;
mod color;
mod compositor;
mod config;
mod cursor;
mod desktop;
mod frame;
mod input;
mod ipc;
mod layout;
mod logging;
mod notify;
mod protocol;
mod rendering;
mod session;
mod shell;
mod switcher;
mod system_info;

fn main() -> ExitCode {
    let command = match cli::parse() {
        Ok(command) => command,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };

    let socket = match command {
        cli::Command::Help => {
            println!("{}", cli::help());
            return ExitCode::SUCCESS;
        }
        cli::Command::Version => {
            println!("sweets {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        cli::Command::SystemInfo { json } => {
            let info = system_info::local();
            if json {
                match serde_json::to_string(&info) {
                    Ok(json) => println!("{json}"),
                    Err(error) => {
                        eprintln!("failed to serialize system information: {error}");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                system_info::print(&info);
            }
            return ExitCode::SUCCESS;
        }
        cli::Command::CheckConfig(path) => return check_config(path),
        cli::Command::DumpConfigSchema => {
            println!(
                "{}",
                sweets_config::config_schema(env!("CARGO_PKG_VERSION"))
            );
            return ExitCode::SUCCESS;
        }
        cli::Command::InitConfig(path) => return init_config(path),
        cli::Command::Msg(arguments) => return ipc::client::run(arguments),
        cli::Command::Run { socket } => socket,
    };

    if let Err(error) = logging::init() {
        eprintln!("failed to initialize logging: {error}");
        return ExitCode::FAILURE;
    }

    let backend = match backend::BackendMode::from_env() {
        Ok(backend) => backend,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let config = startup_config(backend.into());
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting Sweets");

    match compositor::run(&config, backend, socket.as_deref()) {
        Ok(()) => {
            tracing::info!("Sweets stopped cleanly");
            ExitCode::SUCCESS
        }
        Err(error) => {
            tracing::error!(%error, "Sweets stopped with an error");
            ExitCode::FAILURE
        }
    }
}

fn init_config(path: Option<std::path::PathBuf>) -> ExitCode {
    let explicit = path.is_some();
    match config::init::write(path) {
        Ok(path) => {
            println!("created {}", path.display());
            let check = if explicit {
                cli::ConfigCheck::File(path)
            } else {
                cli::ConfigCheck::Resolved
            };
            check_config(check)
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn check_config(check: cli::ConfigCheck) -> ExitCode {
    let backend = match backend::BackendMode::from_env() {
        Ok(backend) => backend.into(),
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let attempt = match check {
        cli::ConfigCheck::Resolved => sweets_config::load_user_attempt_for(backend),
        cli::ConfigCheck::File(path) => sweets_config::load_explicit_attempt_for(path, backend),
        cli::ConfigCheck::Managed(path) => sweets_config::load_managed_attempt_for(path, backend),
    };
    let attempt = match attempt {
        Ok(attempt) => attempt,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    match attempt.result() {
        Ok(loaded) => {
            if let Err(error) = config::keymap::validate(loaded) {
                return report_config_failure(attempt.source_graph(), &error);
            }
            if let Err(error) =
                config::artwork::load(loaded.config(), loaded.path(), &mut Vec::new())
            {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
            print_config_deprecation(loaded.config().window_rule_deprecation());
            if loaded.origin() == sweets_config::ConfigOrigin::MissingDefaults {
                println!(
                    "configuration valid: {} (missing; defaults apply)",
                    loaded.path().display()
                );
            } else {
                println!("configuration valid: {}", loaded.path().display());
            }
            println!(
                "{}",
                ConfigSources {
                    graph: attempt.source_graph(),
                    attempted: false,
                }
            );
            ExitCode::SUCCESS
        }
        Err(error) => report_config_failure(attempt.source_graph(), error),
    }
}

fn report_config_failure(
    graph: &sweets_config::ConfigSourceGraph,
    error: &sweets_config::ConfigError,
) -> ExitCode {
    eprintln!(
        "{}",
        ConfigSources {
            graph,
            attempted: true,
        }
    );
    eprintln!("{error}");
    ExitCode::FAILURE
}

struct ConfigSources<'a> {
    graph: &'a sweets_config::ConfigSourceGraph,
    attempted: bool,
}

impl std::fmt::Display for ConfigSources<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sources = self.graph.sources();
        if sources.is_empty() {
            return if self.attempted {
                write!(formatter, "configuration sources attempted: none")
            } else {
                write!(formatter, "configuration sources: built-in defaults")
            };
        }
        if self.attempted {
            write!(formatter, "configuration sources attempted (in order):")?;
        } else {
            write!(formatter, "configuration sources (evaluation order):")?;
        }
        for (index, source) in sources.iter().enumerate() {
            write!(
                formatter,
                "\n  {}. {}",
                index + 1,
                source.observed().display()
            )?;
        }
        Ok(())
    }
}

fn print_config_deprecation(deprecation: sweets_config::WindowRuleDeprecation) {
    if let Some(summary) = deprecation.summary() {
        eprintln!("configuration warning: {summary}");
    }
}

fn log_config_deprecation(config: &sweets_config::Config) {
    if let Some(summary) = config.window_rule_deprecation().summary() {
        tracing::warn!(%summary, "configuration uses a deprecated window-rule API");
    }
}

fn startup_config(backend: sweets_config::ConfigBackend) -> config::StartupConfig {
    let attempt = match sweets_config::load_user_attempt_for(backend) {
        Ok(attempt) => attempt,
        Err(error) => {
            tracing::error!(%error, "configuration rejected; using safe defaults");
            return config::StartupConfig::fallback(
                error,
                sweets_config::resolve_watch_paths().unwrap_or_default(),
                Vec::new(),
                sweets_config::ConfigSourceGraph::default(),
                backend,
            );
        }
    };
    let watch_paths = attempt.watch_paths().to_vec();
    let retry_paths = attempt.source_graph().retry_paths();
    let source_graph = attempt.source_graph().clone();
    match attempt.into_result().and_then(|loaded| {
        config::keymap::validate(&loaded)?;
        Ok(loaded)
    }) {
        Ok(loaded) if loaded.origin() == sweets_config::ConfigOrigin::MissingDefaults => {
            tracing::info!(
                searched = ?watch_paths,
                "no configuration file found; using built-in defaults"
            );
            config::StartupConfig::loaded(loaded, backend)
        }
        Ok(loaded) => {
            log_config_deprecation(loaded.config());
            tracing::info!(
                path = %loaded.path().display(),
                "loaded configuration"
            );
            config::StartupConfig::loaded(loaded, backend)
        }
        Err(error) => {
            tracing::error!(%error, "configuration rejected; using safe defaults");
            config::StartupConfig::fallback(error, watch_paths, retry_paths, source_graph, backend)
        }
    }
}
