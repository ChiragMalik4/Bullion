//! Tells the readiness service whether the database answers. `/ready` only reads the result,
//! so requests to that public address never reach the database.

use std::sync::Arc;
use std::time::Duration;

use application::ReadinessService;
use tokio::time::{MissedTickBehavior, interval};
use tracing::{info, warn};

use crate::composition::Database;

const PAUSE: Duration = Duration::from_secs(5);

/// Never ends. Logs a change once, not every attempt.
pub async fn watch(database: Database, readiness: Arc<ReadinessService>) {
    let mut works = true;
    let mut pause = interval(PAUSE);
    pause.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        pause.tick().await;
        let answer = database.ping().await;
        match &answer {
            Err(error) if works => warn!(reason = %error, "the database is lost"),
            Ok(()) if !works => info!("the database is back"),
            _ => {}
        }
        works = answer.is_ok();
        readiness.report_database(works);
    }
}
