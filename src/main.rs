use std::process::ExitCode;

mod animation;
mod backend;
mod capture;
mod cli;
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

fn main() -> ExitCode {
    let command = match cli::parse() {
        Ok(command) => command,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };

    match command {
        cli::Command::Help => {
            println!("{}", cli::help());
            return ExitCode::SUCCESS;
        }
        cli::Command::Version => {
            println!("sweets {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        cli::Command::CheckConfig(path) => return check_config(path),
        cli::Command::InitConfig(path, template) => return init_config(path, template),
        cli::Command::Msg(arguments) => return ipc::client::run(arguments),
        cli::Command::Run => {}
    }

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

    match compositor::run(&config, backend) {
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

fn init_config(path: Option<std::path::PathBuf>, template: config::init::Template) -> ExitCode {
    let explicit = path.is_some();
    match config::init::write(path, template) {
        Ok(path) => {
            println!("created {}", path.display());
            check_config(explicit.then_some(path))
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn check_config(path: Option<std::path::PathBuf>) -> ExitCode {
    let backend = match backend::BackendMode::from_env() {
        Ok(backend) => backend.into(),
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let result = match path {
        Some(path) => sweets_config::load_explicit_for(&path, backend)
            .map(|config| (path, false, config.window_rule_deprecation())),
        None => sweets_config::load_user_for(backend).map(|loaded| {
            let missing = loaded.origin() == sweets_config::ConfigOrigin::MissingDefaults;
            (
                loaded.path().to_path_buf(),
                missing,
                loaded.config().window_rule_deprecation(),
            )
        }),
    };
    match result {
        Ok((path, true, deprecation)) => {
            print_config_deprecation(deprecation);
            println!(
                "configuration valid: {} (missing; defaults apply)",
                path.display()
            );
            ExitCode::SUCCESS
        }
        Ok((path, false, deprecation)) => {
            print_config_deprecation(deprecation);
            println!("configuration valid: {}", path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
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
                backend,
            );
        }
    };
    let watch_paths = attempt.watch_paths().to_vec();
    let retry_paths = attempt.source_graph().retry_paths();
    match attempt.into_result() {
        Ok(loaded) if loaded.origin() == sweets_config::ConfigOrigin::MissingDefaults => {
            tracing::debug!(
                path = %loaded.path().display(),
                "configuration is missing; using defaults"
            );
            config::StartupConfig::loaded(loaded)
        }
        Ok(loaded) => {
            log_config_deprecation(loaded.config());
            tracing::info!(
                path = %loaded.path().display(),
                "loaded configuration"
            );
            config::StartupConfig::loaded(loaded)
        }
        Err(error) => {
            tracing::error!(%error, "configuration rejected; using safe defaults");
            config::StartupConfig::fallback(error, watch_paths, retry_paths, backend)
        }
    }
}
