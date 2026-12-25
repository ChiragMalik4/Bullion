//! The server binary: reads the settings, assembles the services, serves HTTP and stops.
//!
//! `composition` is the only module that may name concrete adapters.

mod composition;
mod config;
mod serve;
mod signals;
mod startup;
mod telemetry;

use std::io;
use std::process::ExitCode;

use api::AppState;
use tokio::net::TcpListener;
use tokio::runtime;
use tracing::info;

use serve::{LIMITS, Stopped};
use startup::{Prepared, StartupError};

// Approved dependency (ARCHITECTURE §16), linked now so the graph is compiled and checked.
// Replace this line with real imports when the crate gains code.
use simulator as _;

fn main() -> ExitCode {
    match start() {
        Ok(Stopped::Cleanly) => ExitCode::SUCCESS,
        Ok(Stopped::CutOff) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Every error stops the start before anything is served or written to standard output.
fn start() -> Result<Stopped, StartupError> {
    let prepared = startup::prepare(|name| std::env::var_os(name))?;
    let runtime = runtime::Builder::new_multi_thread().enable_all().build();
    runtime.map_err(system)?.block_on(run(prepared))
}

async fn run(prepared: Prepared) -> Result<Stopped, StartupError> {
    let Prepared {
        config,
        services,
        summary,
    } = prepared;
    let address = config.http_bind_addr.value;
    let bind_failed = |error: io::Error| StartupError::Bind(address, error.kind());
    let listener = TcpListener::bind(address).await.map_err(bind_failed)?;
    // Differs from the setting if that leaves the choice of the port to the system.
    let address = listener.local_addr().map_err(bind_failed)?;
    let signals = signals::listen().map_err(system)?;

    telemetry::start(config.log_level.value, config.log_format.value);
    summary.announce();
    info!(%address, "listening");
    let app = api::router(AppState::new(
        services.readiness.clone(),
        services.request_ids,
    ));
    let not_ready = || services.readiness.begin_shutdown();
    Ok(serve::serve(listener, app, LIMITS, signals, not_ready).await)
}

fn system(error: io::Error) -> StartupError {
    StartupError::System(error.kind())
}
