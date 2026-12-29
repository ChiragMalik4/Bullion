//! The database disappears while the server runs, and comes back.

use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use sqlx::PgPool;

use super::common::Running;
use super::relay::{Line, Relay};
use super::{Db, body};

/// The promise of ADR-0009. The server needs at most seven seconds.
const LIMIT: Duration = Duration::from_secs(10);

/// Asks `/ready` until it answers with this code. `/health` must not change meanwhile.
fn wait_for(server: &Running, code: u16) {
    let start = Instant::now();
    loop {
        let reply = server.send("GET /ready", "");
        let health = server.send("GET /health", "");
        assert!(health.starts_with("HTTP/1.1 200 OK"), "{health}");
        if reply.starts_with(&format!("HTTP/1.1 {code} ")) {
            let (status, check) = match code {
                200 => ("READY", "OK"),
                _ => ("NOT_READY", "FAILED"),
            };
            let expected = json!({ "name": "DATABASE", "status": check });
            assert_eq!(body(&reply)["status"], status);
            assert_eq!(body(&reply)["checks"][1], expected);
            return;
        }
        assert!(start.elapsed() < LIMIT, "still not {code}: {reply}");
        thread::sleep(Duration::from_millis(200));
    }
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_lost_database_is_reported_and_found_again(pool: PgPool) {
    let db = Db::new(pool);
    let relay = Relay::to(&db.port);
    let server = db.start(&[("DATABASE_PORT", &relay.port), ("LOG_FORMAT", "json")]);
    wait_for(&server, 200);
    for line in [Line::Closed, Line::Silent] {
        relay.set(line);
        wait_for(&server, 503);
        // Long enough for another attempt, which must not be logged again.
        thread::sleep(Duration::from_secs(6));
        relay.set(Line::Works);
        wait_for(&server, 200);
    }
    let stdout = server.kill();
    for message in ["the database is lost", "the database is back"] {
        assert_eq!(stdout.matches(message).count(), 2, "{stdout}");
    }
    relay.set(Line::Closed);
    db.unused().await;
}

/// The lines of the server go silent and never come back, while new ones work: nothing tells
/// the server about it. It must not report a lost database for as long as TCP waits.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_server_recovers_from_a_connection_that_never_answers_again(pool: PgPool) {
    let db = Db::new(pool);
    let relay = Relay::to(&db.port);
    let server = db.start(&[("DATABASE_PORT", &relay.port)]);
    wait_for(&server, 200);
    relay.lose_connections();
    wait_for(&server, 503);
    wait_for(&server, 200);
    assert!(relay.given_up() >= 1);
    server.kill();
    relay.set(Line::Closed);
    db.unused().await;
}

/// Without a database there is nothing to wait for. Only Unix can send the signal.
#[cfg(unix)]
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_server_stops_cleanly_without_its_database(pool: PgPool) {
    let db = Db::new(pool);
    for line in [Line::Closed, Line::Silent] {
        let relay = Relay::to(&db.port);
        let server = db.start(&[("DATABASE_PORT", &relay.port)]);
        relay.set(line);
        let start = Instant::now();
        let id = server.id().to_string();
        let sent = std::process::Command::new("kill")
            .args(["-TERM", &id])
            .status();
        assert!(sent.unwrap().success());
        let (code, stdout, stderr) = server.wait();
        assert_eq!((code, stderr.as_str()), (Some(0), ""), "{stdout}");
        assert!(start.elapsed() < Duration::from_secs(3));
        relay.set(Line::Closed);
    }
    db.unused().await;
}
