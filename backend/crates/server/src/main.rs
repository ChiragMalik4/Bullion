//! The server binary: reads the settings, assembles the services, serves HTTP and stops.
//!
//! `composition` is the only module that may name concrete adapters.

mod cleanup;
mod composition;
mod config;
mod database_monitor;
mod serve;
mod settings;
mod signals;
mod startup;
mod telemetry;

use std::io;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use api::AppState;
use tokio::net::TcpListener;
use tokio::runtime;
use tokio::time::timeout;
use tracing::{info, warn};

use config::Config;
use serve::{LIMITS, Stopped};
use startup::{Prepared, StartupError};

// Approved dependency (ARCHITECTURE §16), linked now so the graph is compiled and checked.
// Replace this line with real imports when the crate gains code.
use simulator as _;

/// For the connections to the database, after the last request. Together with
/// `LIMITS.shutdown` less than the ten seconds that Docker waits.
const CLOSE_LIMIT: Duration = Duration::from_secs(1);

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
    let config = Config::load(|name| std::env::var_os(name)).map_err(StartupError::Settings)?;
    let runtime = runtime::Builder::new_multi_thread().enable_all().build();
    runtime.map_err(system)?.block_on(run(config))
}

async fn run(config: Config) -> Result<Stopped, StartupError> {
    let Prepared {
        config,
        services,
        summary,
    } = startup::prepare(config).await?;
    let address = config.http_bind_addr.value;
    let bind_failed = |error: io::Error| StartupError::Bind(address, error.kind());
    let listener = TcpListener::bind(address).await.map_err(bind_failed)?;
    // Differs from the setting if that leaves the choice of the port to the system.
    let address = listener.local_addr().map_err(bind_failed)?;
    let signals = signals::listen().map_err(system)?;

    telemetry::start(config.log_level.value, config.log_format.value);
    summary.announce();
    info!(%address, "listening");
    let readiness = services.app.readiness.clone();
    let app = api::router(AppState::new(services.app));
    let database = services.database;
    let watch = database_monitor::watch(database.clone(), readiness.clone());
    let monitor = tokio::spawn(watch);
    let clean_up = Arc::new(services.clean_up);
    let run = move || {
        let clean_up = clean_up.clone();
        async move { clean_up.run().await }
    };
    let cleaner = tokio::spawn(cleanup::repeat(cleanup::SCHEDULE, signals.clone(), run));
    let not_ready = || readiness.begin_shutdown();
    let background = services.background;
    let finished = background.finish();
    let stopped = serve::serve(listener, app, LIMITS, signals, not_ready, finished).await;
    let lost_tasks = background.stop().await;
    if lost_tasks > 0 {
        warn!(
            lost_tasks,
            "stopped before every task in the background was finished"
        );
    }
    monitor.abort();
    // Has ended by itself at the first request to stop.
    cleaner.abort();
    // If the database is away, there is nothing to end properly.
    let _in_time = timeout(CLOSE_LIMIT, database.close()).await;
    Ok(stopped)
}

fn system(error: io::Error) -> StartupError {
    StartupError::System(error.kind())
}
