//! The exact limits, in virtual time and without a network.

use std::convert::Infallible;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use axum::routing::{get, post};
use futures_util::stream;
use serde_json::Value;
use tokio::time::{Instant, sleep};
use tower::ServiceExt as _;

use super::with_routes;
use crate::body::{JsonBody, MAX_BYTES, MAX_PAUSE};

async fn status_of(body: Body) -> u16 {
    let accept = async |_: JsonBody<Value>| ();
    let app = with_routes(Router::new().route("/", post(accept)));
    let request = Request::post("/").header("content-type", "application/json");
    let response = app.oneshot(request.body(body).unwrap()).await.unwrap();
    response.status().as_u16()
}

/// A body of unknown length: each part arrives after the pause.
fn parts(parts: Vec<String>, pause: Duration) -> Body {
    Body::from_stream(stream::unfold(
        parts.into_iter(),
        move |mut parts| async move {
            sleep(pause).await;
            parts.next().map(|part| (Ok::<_, Infallible>(part), parts))
        },
    ))
}

/// A JSON number padded to the given size.
fn json_of(size: usize) -> String {
    " ".repeat(size - 1) + "1"
}

#[tokio::test]
async fn the_size_limit_is_exactly_64_kib() {
    assert_eq!(MAX_BYTES, 65_536);
    let split = |size: usize| {
        let half = " ".repeat(size / 2);
        parts(
            vec![half.clone(), json_of(size - half.len())],
            Duration::ZERO,
        )
    };
    assert_eq!(status_of(Body::from(json_of(MAX_BYTES))).await, 200);
    assert_eq!(status_of(Body::from(json_of(MAX_BYTES + 1))).await, 413);
    assert_eq!(status_of(split(MAX_BYTES)).await, 200);
    assert_eq!(status_of(split(MAX_BYTES + 1)).await, 413);
}

/// The limit counts from the last part that arrived, not from the start.
#[tokio::test(start_paused = true)]
async fn only_a_pause_of_ten_seconds_is_too_long() {
    assert_eq!(MAX_PAUSE, Duration::from_secs(10));
    let digits = || vec!["1".to_owned(); 5];
    let short = MAX_PAUSE - Duration::from_millis(1);
    let started = Instant::now();
    assert_eq!(status_of(parts(digits(), short)).await, 200);
    assert!(started.elapsed() > MAX_PAUSE * 4);
    let long = MAX_PAUSE + Duration::from_millis(1);
    let started = Instant::now();
    assert_eq!(status_of(parts(digits(), long)).await, 408);
    assert_eq!(started.elapsed(), MAX_PAUSE);
}

#[tokio::test]
async fn a_body_that_breaks_off_is_malformed() {
    let broken = stream::iter([Ok("1"), Err(std::io::Error::other("private"))]);
    assert_eq!(status_of(Body::from_stream(broken)).await, 400);
}

/// A time limit could end an order in the middle of its commit.
#[tokio::test(start_paused = true)]
async fn a_slow_handler_is_never_cut_off() {
    let hour = Duration::from_secs(3600);
    let slow = async move || sleep(hour).await;
    let app = with_routes(Router::new().route("/", get(slow)));
    let request = Request::get("/").body(Body::empty()).unwrap();
    assert_eq!(app.oneshot(request).await.unwrap().status(), 200);
}
