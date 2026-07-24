use std::process::ExitCode;

mod logging;

fn main() -> ExitCode {
    if let Err(error) = logging::init() {
        eprintln!("failed to initialize logging: {error}");
        return ExitCode::FAILURE;
    }

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        "initialized Sweets dependency baseline"
    );

    ExitCode::SUCCESS
}
