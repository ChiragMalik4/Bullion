use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, post};
use serde_json::{Value, json};

use super::client::{Reply, Server};
use super::{Fixture, with_routes};
use crate::body::JsonBody;

pub(super) const JSON: (&str, &str) = ("Content-Type", "application/json");

/// Checks every field, so that nothing can be missing or added unnoticed.
pub(super) fn assert_problem(
    reply: &Reply,
    status: u16,
    code: &str,
    title: &str,
    detail: Option<&str>,
) {
    let slug = code.to_lowercase().replace('_', "-");
    let mut expected = json!({
        "type": format!("https://bullion.invalid/problems/{slug}"),
        "title": title,
        "status": status,
        "code": code,
        "request_id": reply.request_id(),
    });
    if let Some(detail) = detail {
        expected["detail"] = detail.into();
    }
    assert_eq!((reply.status, reply.json()), (status, expected));
    let content_type = reply.header("content-type");
    assert_eq!(content_type, Some("application/problem+json"));
    assert_eq!(reply.header("cache-control"), Some("no-store"));
}

fn assert_internal(reply: &Reply) {
    assert_problem(reply, 500, "INTERNAL_ERROR", "Internal error", None);
}

#[tokio::test]
async fn an_unknown_path_is_not_found() {
    let server = Fixture::new().serve().await;
    let detail = Some("There is nothing at this address.");
    for path in ["/", "/healthy", "/health/", "/api/v1/orders", "/%00"] {
        for method in ["GET", "POST", "INVENTED"] {
            let reply = server.send(&format!("{method} {path}"), &[], "").await;
            assert_problem(&reply, 404, "NOT_FOUND", "Not found", detail);
        }
    }
}

#[tokio::test]
async fn a_wrong_method_is_answered_with_the_allowed_ones() {
    let server = Fixture::new().serve().await;
    let title = "Method not allowed";
    let detail = Some("This address does not support the method.");
    for path in ["/health", "/ready"] {
        for method in ["POST", "PUT", "DELETE", "OPTIONS", "INVENTED"] {
            let reply = server.send(&format!("{method} {path}"), &[], "").await;
            assert_problem(&reply, 405, "METHOD_NOT_ALLOWED", title, detail);
            assert_eq!(reply.header("allow"), Some("GET,HEAD"), "{method}");
        }
    }
}

#[tokio::test]
async fn a_head_request_gets_no_body() {
    let server = Fixture::new().serve().await;
    for (path, status) in [("/health", 200), ("/ready", 200), ("/unknown", 404)] {
        let reply = server.send(&format!("HEAD {path}"), &[], "").await;
        assert_eq!((reply.status, reply.body.as_str()), (status, ""));
        assert!(reply.request_id().starts_with("req_"));
    }
}

/// Whatever a handler or Axum itself answers with an error status, the client gets problem
/// details without the original text.
#[tokio::test]
async fn no_other_error_text_reaches_the_client() {
    const PRIVATE: &str = "private-text";
    let failing = async || -> StatusCode { panic!("{PRIVATE}") };
    let routes = Router::new()
        .route("/panic", get(failing))
        .route(
            "/500",
            get(async || (StatusCode::INTERNAL_SERVER_ERROR, PRIVATE)),
        )
        .route("/502", get(async || (StatusCode::BAD_GATEWAY, PRIVATE)))
        .route(
            "/json",
            get(async || (StatusCode::BAD_REQUEST, axum::Json(PRIVATE))),
        )
        .route("/418", get(async || (StatusCode::IM_A_TEAPOT, PRIVATE)))
        .route("/axum", post(async |_: axum::Json<Value>| ()))
        .route("/works", get(async || PRIVATE));
    let server = Server::start(with_routes(routes)).await;
    for path in ["/panic", "/500", "/502"] {
        assert_internal(&server.get(path).await);
    }
    let detail = Some("The request could not be read.");
    for path in ["/json", "/418"] {
        let reply = server.get(path).await;
        assert_problem(
            &reply,
            400,
            "MALFORMED_REQUEST",
            "Malformed request",
            detail,
        );
    }
    let reply = server.send("POST /axum", &[], "").await;
    assert_eq!(reply.json()["code"], "UNSUPPORTED_MEDIA_TYPE");

    // After a panic the server goes on, and a success is left alone.
    let reply = server.get("/works").await;
    assert_eq!((reply.status, reply.body.as_str()), (200, PRIVATE));
}

#[tokio::test]
async fn a_body_that_cannot_be_used_is_refused() {
    let echo = async |JsonBody(value): JsonBody<Value>| axum::Json(value);
    let routes = Router::new().route("/body", post(echo));
    let server = Server::start(with_routes(routes)).await;
    let post = async |headers: &[(&str, &str)], body: &str| {
        let length = body.len().to_string();
        let mut all = vec![("Content-Length", length.as_str())];
        all.extend_from_slice(headers);
        server.send("POST /body", &all, body).await
    };

    let reply = post(&[JSON], r#"{"quantity":25}"#).await;
    assert_eq!((reply.status, reply.json()), (200, json!({"quantity": 25})));
    let with_charset = ("Content-Type", "Application/JSON; charset=utf-8");
    assert_eq!(post(&[with_charset], "1").await.status, 200);

    let title = "Unsupported media type";
    let detail = Some("The request body must be application/json.");
    for wrong in [
        "text/plain",
        "application/jsonp",
        "application/problem+json",
        "",
    ] {
        let reply = post(&[("Content-Type", wrong)], "{}").await;
        assert_problem(&reply, 415, "UNSUPPORTED_MEDIA_TYPE", title, detail);
    }
    let reply = post(&[], "{}").await;
    assert_problem(&reply, 415, "UNSUPPORTED_MEDIA_TYPE", title, detail);

    let detail = Some("The request could not be read.");
    for wrong in ["", "{", "{} {}", "not json"] {
        let reply = post(&[JSON], wrong).await;
        assert_problem(
            &reply,
            400,
            "MALFORMED_REQUEST",
            "Malformed request",
            detail,
        );
    }

    // Refused because of the announced size: the body was never sent.
    let announced = [JSON, ("Content-Length", "65537")];
    let reply = server.send("POST /body", &announced, "").await;
    let detail = Some("The request body is too large.");
    assert_problem(
        &reply,
        413,
        "PAYLOAD_TOO_LARGE",
        "Payload too large",
        detail,
    );
}

/// Waits for the real limit of ten seconds.
#[tokio::test]
async fn a_body_that_stops_arriving_times_out() {
    let accept = async |_: JsonBody<Value>| ();
    let routes = Router::new().route("/body", post(accept));
    let server = Server::start(with_routes(routes)).await;
    let announced = [JSON, ("Content-Length", "100")];
    let reply = server.send("POST /body", &announced, "{\"half\":").await;
    let detail = Some("The request body did not arrive in time.");
    assert_problem(&reply, 408, "REQUEST_TIMEOUT", "Request timeout", detail);
}
