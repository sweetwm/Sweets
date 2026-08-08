use std::process::ExitCode;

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
        cli::Command::Msg(arguments) => return ipc::client::run(arguments),
        cli::Command::Run => {}
    }

    if let Err(error) = logging::init() {
        eprintln!("failed to initialize logging: {error}");
        return ExitCode::FAILURE;
    }

    let config = startup_config();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting Sweets");

    match compositor::run(&config) {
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

fn check_config(path: Option<std::path::PathBuf>) -> ExitCode {
    let result = match path {
        Some(path) => sweets_config::load_explicit(&path).map(|_| (path, false)),
        None => sweets_config::load_user().map(|loaded| {
            let missing = loaded.origin() == sweets_config::ConfigOrigin::MissingDefaults;
            (loaded.path().to_path_buf(), missing)
        }),
    };
    match result {
        Ok((path, true)) => {
            println!(
                "configuration valid: {} (missing; defaults apply)",
                path.display()
            );
            ExitCode::SUCCESS
        }
        Ok((path, false)) => {
            println!("configuration valid: {}", path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn startup_config() -> config::StartupConfig {
    let attempt = match sweets_config::load_user_attempt() {
        Ok(attempt) => attempt,
        Err(error) => {
            tracing::error!(%error, "configuration rejected; using safe defaults");
            return config::StartupConfig::fallback(
                error,
                sweets_config::resolve_watch_paths().unwrap_or_default(),
                Vec::new(),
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
            tracing::info!(
                path = %loaded.path().display(),
                "loaded configuration"
            );
            config::StartupConfig::loaded(loaded)
        }
        Err(error) => {
            tracing::error!(%error, "configuration rejected; using safe defaults");
            config::StartupConfig::fallback(error, watch_paths, retry_paths)
        }
    }
}
