use application::UnavailableReason;
use application::test_support::fakes::Mode;
use serde_json::{Value, json};

use super::Fixture;

fn features(trading: &Value) -> Value {
    json!([
        { "name": "INSTRUMENTS", "status": "AVAILABLE" },
        { "name": "HISTORICAL_DATA", "status": "AVAILABLE" },
        { "name": "LIVE_QUOTES", "status": "AVAILABLE" },
        { "name": "MARKET_DEPTH", "status": "AVAILABLE" },
        trading,
    ])
}

fn ready(status: &str, database: &str, trading: &Value) -> Value {
    json!({
        "status": status,
        "checks": [
            { "name": "PROVIDER_CONFIGURATION", "status": "OK" },
            { "name": "DATABASE", "status": database },
        ],
        "features": features(trading),
    })
}

#[tokio::test]
async fn a_feature_that_does_not_work_leaves_the_server_ready() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let works = json!({ "name": "TRADING", "status": "AVAILABLE" });
    let reply = server.get("/ready").await;
    assert_eq!(
        (reply.status, reply.json()),
        (200, ready("READY", "OK", &works))
    );
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert_eq!(reply.header("cache-control"), Some("no-store"));

    let starting = Mode::Unavailable(UnavailableReason::Starting);
    fixture.execution.set_mode(starting);
    let fails = json!({
        "name": "TRADING", "status": "UNAVAILABLE", "reason": "DEPENDENCY_UNAVAILABLE"
    });
    let reply = server.get("/ready").await;
    assert_eq!(
        (reply.status, reply.json()),
        (200, ready("READY", "OK", &fails))
    );
}

/// `/ready` changes, in the same form and not as problem details; `/health` does not.
#[tokio::test]
async fn a_server_that_stops_is_healthy_but_not_ready() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    fixture.readiness.begin_shutdown();
    let works = json!({ "name": "TRADING", "status": "AVAILABLE" });
    let reply = server.get("/ready").await;
    let expected = ready("NOT_READY", "OK", &works);
    assert_eq!((reply.status, reply.json()), (503, expected));
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert!(reply.request_id().starts_with("req_"));

    let reply = server.get("/health").await;
    assert_eq!((reply.status, reply.json()), (200, json!({"status": "ok"})));
    assert_eq!(reply.header("cache-control"), Some("no-store"));
}

/// The server can come back without a restart, but not once it stops.
#[tokio::test]
async fn a_server_without_its_database_is_healthy_but_not_ready() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let works = json!({ "name": "TRADING", "status": "AVAILABLE" });
    for (database, code, status, check) in [
        (false, 503, "NOT_READY", "FAILED"),
        (true, 200, "READY", "OK"),
    ] {
        fixture.readiness.report_database(database);
        let reply = server.get("/ready").await;
        let expected = ready(status, check, &works);
        assert_eq!((reply.status, reply.json()), (code, expected));
        assert_eq!(server.get("/health").await.status, 200);
    }
    fixture.readiness.begin_shutdown();
    fixture.readiness.report_database(true);
    assert_eq!(server.get("/ready").await.status, 503);
}

/// Every reason has the name documented in `ARCHITECTURE` §7.6.
#[test]
fn reasons_have_their_documented_names() {
    use UnavailableReason::{
        DependencyUnavailable, Disabled, NotImplemented, NotSupported, Starting,
    };
    for (reason, name) in [
        (NotImplemented, "NOT_IMPLEMENTED"),
        (Disabled, "DISABLED"),
        (NotSupported, "NOT_SUPPORTED"),
        (Starting, "STARTING"),
        (DependencyUnavailable, "DEPENDENCY_UNAVAILABLE"),
    ] {
        assert_eq!(crate::reason_name(reason), name);
    }
}
