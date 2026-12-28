//! What is logged for each request. All tests share one log, because a program has only one
//! subscriber; they find their lines by request ID.

use std::io::{self, Write};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, post};
use serde_json::Value;
use tokio::io::AsyncWriteExt as _;
use tokio::time::{sleep, timeout};
use tracing_subscriber::filter::LevelFilter;

use super::client::Server;
use super::{Fixture, with_routes};
use crate::body::JsonBody;

static LOG: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct Shared;

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut log = LOG.lock().unwrap_or_else(PoisonError::into_inner);
        log.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Records everything, also what no LOG_LEVEL but `trace` would show.
pub(super) fn record() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let log = tracing_subscriber::fmt().json().flatten_event(true);
        log.with_max_level(LevelFilter::TRACE)
            .with_writer(|| Shared)
            .init();
    });
}

pub(super) fn text() -> String {
    let log = LOG.lock().unwrap_or_else(PoisonError::into_inner);
    String::from_utf8(log.clone()).unwrap()
}

/// The lines of one request. Waits a moment, as the reply may arrive before the last line.
pub(super) async fn lines_of(request_id: &str) -> Vec<Value> {
    let find = async {
        loop {
            let text = text();
            let lines = text.lines().map(|l| serde_json::from_str(l).unwrap());
            let own: Vec<Value> = lines
                .filter(|line: &Value| line["span"]["request_id"] == request_id)
                .collect();
            if !own.is_empty() {
                return own;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    let found = timeout(Duration::from_secs(5), find).await;
    found.unwrap_or_else(|_| panic!("nothing logged for {request_id}"))
}

/// Expects exactly one line and returns level, method, route, status and code.
async fn summary(request_id: &str) -> [String; 5] {
    let lines = lines_of(request_id).await;
    let [line] = lines.as_slice() else {
        panic!("one line expected: {lines:?}");
    };
    assert_eq!(line["message"], "request finished");
    assert!(line["duration_ms"].is_u64(), "{line}");
    assert!(line["timestamp"].is_string(), "{line}");
    let text = |value: &Value| value.to_string().replace('"', "");
    [
        text(&line["level"]),
        text(&line["span"]["method"]),
        text(&line["span"]["route"]),
        text(&line["status"]),
        text(&line["code"]),
    ]
}

#[tokio::test]
async fn every_request_has_one_line_with_the_same_id() {
    record();
    let fixture = Fixture::new();
    let fails = async || StatusCode::INTERNAL_SERVER_ERROR;
    let routes = Router::new()
        .route("/items/{id}", get(async || ()))
        .route("/fails", get(fails));
    let test = Server::start(with_routes(routes)).await;
    let server = fixture.serve().await;
    let null = "null";
    for (server, id, request, expected) in [
        (
            &server,
            "log-1",
            "GET /health",
            ["DEBUG", "GET", "/health", "200", null],
        ),
        (
            &server,
            "log-2",
            "HEAD /ready",
            ["DEBUG", "HEAD", "/ready", "200", null],
        ),
        (
            &server,
            "log-3",
            "POST /health",
            ["INFO", "POST", "/health", "405", "METHOD_NOT_ALLOWED"],
        ),
        (
            &server,
            "log-4",
            "INVENTED /x",
            ["INFO", "OTHER", "unmatched", "404", "NOT_FOUND"],
        ),
        (
            &test,
            "log-5",
            "GET /items/7",
            ["INFO", "GET", "/items/{id}", "200", null],
        ),
        (
            &test,
            "log-6",
            "GET /fails",
            ["ERROR", "GET", "/fails", "500", "INTERNAL_ERROR"],
        ),
    ] {
        server.send(request, &[("X-Request-Id", id)], "").await;
        assert_eq!(summary(id).await, expected);
        assert_eq!(lines_of(id).await[0]["span"]["request_id_source"], "client");
    }
    let reply = server.get("/health").await;
    let lines = lines_of(reply.request_id()).await;
    assert_eq!(lines[0]["span"]["request_id_source"], "server");

    // Not ready is expected while stopping, so it is not an error.
    fixture.readiness.begin_shutdown();
    let reply = server.get("/ready").await;
    let expected = ["DEBUG", "GET", "/ready", "503", null];
    assert_eq!(summary(reply.request_id()).await, expected);
}

#[tokio::test]
async fn nothing_the_client_wrote_is_logged() {
    record();
    let panics = async |JsonBody(value): JsonBody<Value>| -> StatusCode { panic!("{value}") };
    let routes = Router::new().route("/items/{id}", post(panics));
    let server = Server::start(with_routes(routes)).await;
    let headers = [
        ("X-Request-Id", "marker rejected-id"),
        ("Authorization", "Bearer marker-token"),
        ("Cookie", "marker-cookie"),
        ("User-Agent", "marker-agent"),
        ("Content-Type", "application/json"),
        ("Content-Length", "13"),
    ];
    for request in [
        "POST /items/marker-path?key=marker-query",
        "POST /marker-path?key=marker-query",
        "MARKER /items/marker-path",
    ] {
        let reply = server.send(request, &headers, "\"marker-body\"").await;
        assert!(!lines_of(reply.request_id()).await.is_empty());
        assert!(!reply.body.contains("marker"), "{}", reply.body);
        assert!(!reply.request_id().contains("marker"));
    }
    assert!(!text().to_lowercase().contains("marker"), "{}", text());
}

#[tokio::test]
async fn a_client_that_leaves_is_logged_as_aborted() {
    record();
    let never = async || std::future::pending::<()>().await;
    let routes = Router::new().route("/never", get(never));
    let server = Server::start(with_routes(routes)).await;
    let mut stream = server.connect().await;
    let request = b"GET /never HTTP/1.1\r\nHost: test\r\nX-Request-Id: leaves\r\n\r\n";
    stream.write_all(request).await.unwrap();
    sleep(Duration::from_millis(100)).await;
    drop(stream);
    let lines = lines_of("leaves").await;
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["message"], "request aborted");
    assert_eq!(lines[0]["span"]["route"], "/never");
}
