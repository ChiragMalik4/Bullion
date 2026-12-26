//! Talks to the real program over HTTP.

use std::net::TcpListener;

use serde_json::{Value, json};
use sqlx::PgPool;

use super::{Db, body};

const JSON_LOG: (&str, &str) = ("LOG_FORMAT", "json");

fn request_id(reply: &str) -> &str {
    let line = reply.lines().find_map(|l| l.strip_prefix("x-request-id: "));
    line.unwrap()
}

/// Every line of standard output, all of which must be JSON.
fn log(stdout: &str) -> Vec<Value> {
    let lines = stdout.lines().map(|l| serde_json::from_str(l).unwrap());
    lines.collect()
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn health_and_readiness_are_answered_separately(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[]);
    let reply = server.send("GET /health", "");
    assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
    assert_eq!(body(&reply), json!({ "status": "ok" }));

    // Nothing works yet, and the server is ready all the same.
    let reply = server.send("GET /ready", "");
    assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
    let missing = |name: &str, reason: &str| json!({ "name": name, "status": "UNAVAILABLE", "reason": reason });
    let expected = json!({
        "status": "READY",
        "checks": [
            { "name": "PROVIDER_CONFIGURATION", "status": "OK" },
            { "name": "DATABASE", "status": "OK" },
        ],
        "features": [
            missing("INSTRUMENTS", "NOT_IMPLEMENTED"),
            missing("HISTORICAL_DATA", "NOT_IMPLEMENTED"),
            missing("LIVE_QUOTES", "NOT_IMPLEMENTED"),
            missing("MARKET_DEPTH", "NOT_IMPLEMENTED"),
            missing("TRADING", "DEPENDENCY_UNAVAILABLE"),
        ],
    });
    assert_eq!(body(&reply), expected);
    server.kill();
    db.unused().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_new_request_id_is_a_uuid_of_version_7(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[]);
    let reply = server.send("GET /unknown", "");
    let id = request_id(&reply);
    assert_eq!((&id[..4], &id[18..19], id.len()), ("req_", "7", 40), "{id}");
    assert_eq!(body(&reply)["request_id"], id);
    assert_eq!(body(&reply)["code"], "NOT_FOUND");
    let reply = server.send("GET /health", "X-Request-Id: my-id_1\r\n");
    assert_eq!(request_id(&reply), "my-id_1");
    server.kill();
    db.unused().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_json_log_has_the_startup_facts_and_every_request(pool: PgPool) {
    let db = Db::new(pool);
    let mut server = db.start(&[JSON_LOG, ("LOG_LEVEL", "debug")]);
    let private = "X-Request-Id: private id\r\nAuthorization: Bearer private\r\n";
    let reply = server.send("GET /private?key=private", private);
    let id = request_id(&reply).to_owned();
    server.wait_for(&id);
    let stdout = server.kill();
    assert!(!stdout.contains("private"), "{stdout}");
    let log = log(&stdout);

    assert_eq!(log[0]["message"], "startup checks passed");
    let settings = log[0]["settings"].as_str().unwrap();
    assert!(settings.contains("MARKET_DATA_MODE=simulated (default), "));
    assert!(settings.contains(", DATABASE_PASSWORD=(hidden), "));
    assert!(settings.ends_with("LOG_LEVEL=debug, LOG_FORMAT=json"));
    let features = log[0]["features"].as_str().unwrap();
    assert!(features.starts_with("INSTRUMENTS=NOT_IMPLEMENTED, "));
    assert!(features.ends_with(", TRADING=DEPENDENCY_UNAVAILABLE"));
    assert_eq!(log[1]["message"], "listening");

    let line = log.iter().find(|l| l["span"]["request_id"] == *id).unwrap();
    assert_eq!(line["message"], "request finished");
    assert_eq!(
        (&line["status"], &line["code"]),
        (&json!(404), &json!("NOT_FOUND"))
    );
    assert_eq!(line["span"]["route"], "unmatched");
    db.unused().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_log_level_is_respected(pool: PgPool) {
    let db = Db::new(pool);
    let mut server = db.start(&[JSON_LOG]);
    let quiet = request_id(&server.send("GET /health", "")).to_owned();
    let shown = request_id(&server.send("GET /unknown", "")).to_owned();
    server.wait_for(&shown);
    let stdout = server.kill();
    assert!(!stdout.contains(&quiet), "{stdout}");
    db.unused().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_address_in_use_stops_the_start(pool: PgPool) {
    let db = Db::new(pool);
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = other.local_addr().unwrap().to_string();
    for format in ["text", "json"] {
        let settings = [("HTTP_BIND_ADDR", address.as_str()), ("LOG_FORMAT", format)];
        let expected = format!(
            "Bullion cannot start: HTTP_BIND_ADDR={address} cannot be used: address in use.\n"
        );
        assert_eq!(db.refusal(&settings), expected);
    }
    db.unused().await;
}

/// Windows has no safe way to send these signals to another program, so there this is
/// checked by hand. What follows a signal is tested everywhere, in `serve`.
#[cfg(unix)]
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_signal_stops_the_program_cleanly(pool: PgPool) {
    let db = Db::new(pool);
    for signal in ["-TERM", "-INT"] {
        let server = db.start(&[JSON_LOG]);
        server.send("GET /health", "");
        let id = server.id().to_string();
        let sent = std::process::Command::new("kill")
            .args([signal, &id])
            .status();
        assert!(sent.unwrap().success());
        let (code, stdout, stderr) = server.wait();
        assert_eq!((code, stderr.as_str()), (Some(0), ""), "{signal}: {stdout}");
        let log = log(&stdout);
        let messages: Vec<_> = log
            .iter()
            .map(|line| line["message"].as_str().unwrap())
            .collect();
        assert_eq!(messages[1..], ["listening", "stopping", "stopped"]);
    }
    db.unused().await;
}
