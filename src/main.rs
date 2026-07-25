use std::process::ExitCode;

mod backend;
mod compositor;
mod desktop;
mod input;
mod layout;
mod logging;
mod protocol;
mod rendering;
mod session;
mod shell;

fn main() -> ExitCode {
    if let Err(error) = logging::init() {
        eprintln!("failed to initialize logging: {error}");
        return ExitCode::FAILURE;
    }

    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting Sweets");

    match compositor::run() {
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
