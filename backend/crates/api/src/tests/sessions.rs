//! Login, refresh, logout and the list of sessions over HTTP. What is stored is tested in
//! `application` and `infrastructure`; here it is what the client sees.

use std::time::Duration;

use application::ports::{AccessTokens as _, SessionStore as _};
use application::ports::{NewSession, SessionStart};
use application::test_support::fakes::CommitFault;
use application::test_support::samples::{Samples, at};
use domain::policy::{ACCESS_TOKEN_LIFETIME, SESSION_LIFETIME};
use domain::{SessionId, UserId};
use serde_json::{Value, json};

use super::Fixture;
use super::auth::{assert_code, register, valid};
use super::client::{Reply, Server};
use super::log::{lines_of, record, text};
use super::openapi::{assert_described, document};
use super::problem::{JSON, assert_problem};

pub(super) const EMAIL: &str = "asha@example.com";
pub(super) const PASSWORD: &str = "a long enough secret";
pub(super) const LOGIN: &str = "/api/v1/auth/login";
const REFRESH: &str = "/api/v1/auth/refresh";
const LOGOUT: &str = "/api/v1/auth/logout";
const SESSIONS: &str = "/api/v1/auth/sessions";
const SESSION: &str = "/api/v1/auth/sessions/{id}";

/// Checks that the answer is one that the contract describes for this operation.
pub(super) fn check(method: &str, path: &str, reply: &Reply) {
    let document = document();
    let responses = &document["paths"][path][method]["responses"];
    let response = &responses[reply.status.to_string()];
    assert!(response.is_object(), "{method} {path}: {}", reply.status);
    assert_described(&document, response, reply);
}

pub(super) async fn post(server: &Server, path: &str, body: &Value) -> Reply {
    let body = body.to_string();
    let length = body.len().to_string();
    let headers = [JSON, ("Content-Length", length.as_str())];
    let reply = server.send(&format!("POST {path}"), &headers, &body).await;
    check("post", path, &reply);
    reply
}

pub(super) async fn login(server: &Server, email: &str, password: &str) -> Reply {
    let body = json!({ "email": email, "password": password });
    post(server, LOGIN, &body).await
}

pub(super) async fn refresh(server: &Server, tokens: &Value) -> Reply {
    let body = json!({ "refresh_token": tokens["refresh_token"] });
    post(server, REFRESH, &body).await
}

pub(super) async fn with_token(server: &Server, first: &str, tokens: &Value) -> Reply {
    let token = format!("Bearer {}", tokens["access_token"].as_str().unwrap());
    server.send(first, &[("Authorization", &token)], "").await
}

async fn logout(server: &Server, tokens: &Value) -> Reply {
    let reply = with_token(server, &format!("POST {LOGOUT}"), tokens).await;
    check("post", LOGOUT, &reply);
    reply
}

pub(super) async fn list(server: &Server, query: &str, tokens: &Value) -> Reply {
    let reply = with_token(server, &format!("GET {SESSIONS}{query}"), tokens).await;
    check("get", SESSIONS, &reply);
    reply
}

async fn end(server: &Server, id: &str, tokens: &Value) -> Reply {
    let reply = with_token(server, &format!("DELETE {SESSIONS}/{id}"), tokens).await;
    check("delete", SESSION, &reply);
    reply
}

/// Registers the user and returns the tokens of their first session.
async fn registered(server: &Server) -> Value {
    register(server, &valid(EMAIL)).await.json()["tokens"].clone()
}

pub(super) fn session_of(fixture: &Fixture, tokens: &Value) -> (UserId, SessionId) {
    let claims = fixture
        .tokens
        .verify(tokens["access_token"].as_str().unwrap());
    let claims = claims.unwrap();
    (claims.user_id, claims.session_id)
}

/// A minute later, so that the limit of a client is not reached.
pub(super) fn next_minute(fixture: &Fixture) {
    fixture.time.advance(Duration::from_secs(60));
}

#[tokio::test]
async fn two_devices_are_signed_in_independently() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let first = register(&server, &valid(EMAIL)).await.json();
    fixture.clock.set(at(60));
    let body =
        json!({ "email": "ASHA@example.com", "password": PASSWORD, "device_label": "Pixel 9" });
    let reply = post(&server, LOGIN, &body).await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    let second = reply.json();
    assert_eq!(second["user"], first["user"]);

    let reply = refresh(&server, &second["tokens"]).await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    let refreshed = reply.json()["tokens"].clone();
    for secret in ["access_token", "refresh_token"] {
        assert_ne!(refreshed[secret], second["tokens"][secret]);
    }

    let reply = list(&server, "", &refreshed).await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    let answer = reply.json();
    let (own, other) = (
        session_of(&fixture, &refreshed).1.to_string(),
        session_of(&fixture, &first["tokens"]).1.to_string(),
    );
    let shown = |session: &Value| {
        let keys = ["id", "device_label", "is_current"];
        keys.map(|key| session.get(key).cloned())
    };
    let data = answer["data"].as_array().unwrap();
    let expected = [
        [Some(json!(own)), Some(json!("Pixel 9")), Some(json!(true))],
        // Without a label the field is missing, not `null`.
        [Some(json!(other)), None, Some(json!(false))],
    ];
    assert_eq!(data.iter().map(shown).collect::<Vec<_>>(), expected);
    assert_eq!(answer["page"], json!({ "next_cursor": null, "limit": 50 }));

    // Ending one leaves the other.
    let reply = end(&server, &other, &refreshed).await;
    assert_eq!((reply.status, reply.body.as_str()), (204, ""));
    let reply = refresh(&server, &first["tokens"]).await;
    assert_code(&reply, 401, "UNAUTHENTICATED");
    let refreshed = refresh(&server, &refreshed).await.json()["tokens"].clone();
    for _ in 0..2 {
        assert_eq!(logout(&server, &refreshed).await.status, 204);
    }
    let reply = refresh(&server, &refreshed).await;
    assert_code(&reply, 401, "UNAUTHENTICATED");
}

#[tokio::test]
async fn a_wrong_password_and_an_unknown_address_get_the_same_answer() {
    let server = Fixture::new().serve().await;
    registered(&server).await;
    let detail = "The email address or the password is wrong.";
    let mut answers = Vec::new();
    for email in [EMAIL, "nobody@example.com"] {
        let reply = login(&server, email, "not the right secret").await;
        let title = "Wrong credentials";
        assert_problem(&reply, 401, "INVALID_CREDENTIALS", title, Some(detail));
        assert_eq!(reply.header("www-authenticate"), Some("Bearer"));
        assert_eq!(reply.header("cache-control"), Some("no-store"));
        let mut answer = reply.json();
        answer["request_id"].take();
        answers.push(answer);
    }
    assert_eq!(answers[0], answers[1]);
}

#[tokio::test]
async fn every_wrong_field_of_a_login_or_refresh_is_named() {
    let server = Fixture::new().serve().await;
    let error = |field: &str, code: &str| json!({ "field": field, "code": code });
    for (path, body, errors) in [
        (
            LOGIN,
            json!({}),
            json!([error("email", "REQUIRED"), error("password", "REQUIRED")]),
        ),
        (
            LOGIN,
            json!({ "email": "asha", "password": "x".repeat(129), "device_label": "" }),
            json!([
                error("email", "INVALID"),
                error("password", "TOO_LONG"),
                error("device_label", "INVALID"),
            ]),
        ),
        (
            REFRESH,
            json!({}),
            json!([error("refresh_token", "REQUIRED")]),
        ),
        (
            REFRESH,
            json!({ "refresh_token": null }),
            json!([error("refresh_token", "REQUIRED")]),
        ),
    ] {
        let reply = post(&server, path, &body).await;
        assert_code(&reply, 422, "VALIDATION_FAILED");
        assert_eq!(reply.json()["errors"], errors);
    }
    // A label at registration is optional, and checked like that of a login.
    let mut body = valid(EMAIL);
    body["device_label"] = json!(" Pixel 9");
    let reply = register(&server, &body).await;
    assert_eq!(
        reply.json()["errors"],
        json!([error("device_label", "INVALID")])
    );
    body["device_label"] = json!("Pixel 9");
    let tokens = register(&server, &body).await.json()["tokens"].clone();
    let sessions = list(&server, "", &tokens).await.json();
    assert_eq!(sessions["data"][0]["device_label"], "Pixel 9");
}

#[tokio::test]
async fn no_worthless_refresh_token_says_why() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let first = registered(&server).await;
    let second = refresh(&server, &first).await.json()["tokens"].clone();
    let mut answers = Vec::new();
    let mut refuse = async |tokens: &Value| {
        let reply = refresh(&server, tokens).await;
        let (title, detail) = ("Not signed in", "A valid token is needed.");
        assert_problem(&reply, 401, "UNAUTHENTICATED", title, Some(detail));
        assert_eq!(reply.header("www-authenticate"), Some("Bearer"));
        let mut answer = reply.json();
        answer["request_id"].take();
        answers.push(answer);
    };
    refuse(&json!({ "refresh_token": "nonsense" })).await;
    refuse(&json!({ "refresh_token": "x".repeat(43) })).await;
    refuse(&json!({ "refresh_token": first["access_token"] })).await;
    // Reuse, which ends the session, and then the token that was still good.
    refuse(&first).await;
    refuse(&second).await;
    next_minute(&fixture);
    let expired = login(&server, EMAIL, PASSWORD).await.json()["tokens"].clone();
    fixture.clock.set(at(0) + SESSION_LIFETIME);
    refuse(&expired).await;
    assert!(answers.iter().all(|answer| *answer == answers[0]));
}

#[tokio::test]
async fn requests_without_a_token_are_limited_together() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let tokens = registered(&server).await;
    // Before the body is read, whatever is in it.
    for _ in 0..3 {
        post(&server, LOGIN, &json!({})).await;
        post(&server, REFRESH, &json!({})).await;
        post(&server, REFRESH, &json!({ "refresh_token": "x" })).await;
    }
    for reply in [
        login(&server, EMAIL, PASSWORD).await,
        refresh(&server, &tokens).await,
    ] {
        assert_code(&reply, 429, "RATE_LIMITED");
        assert!(reply.header("retry-after").is_some());
    }
    // Those with a token have a limit of their own.
    assert_eq!(list(&server, "", &tokens).await.status, 200);
    next_minute(&fixture);
    assert_eq!(refresh(&server, &tokens).await.status, 200);
}

#[tokio::test]
async fn the_sixth_failed_login_is_refused_also_with_the_right_password() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    registered(&server).await;
    for _ in 0..5 {
        let reply = login(&server, EMAIL, "not the right secret").await;
        assert_code(&reply, 401, "INVALID_CREDENTIALS");
    }
    next_minute(&fixture);
    let reply = login(&server, EMAIL, PASSWORD).await;
    assert_code(&reply, 429, "RATE_LIMITED");
    // The first failure was a minute ago.
    assert_eq!(reply.header("retry-after"), Some("840"));
    fixture.time.advance(Duration::from_secs(840));
    assert_eq!(login(&server, EMAIL, PASSWORD).await.status, 200);
}

#[tokio::test]
async fn a_lost_database_and_an_unknown_outcome_are_told_apart() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let tokens = registered(&server).await;
    let id = session_of(&fixture, &tokens).1.to_string();
    let call = async |number| match number {
        0 => login(&server, EMAIL, PASSWORD).await,
        1 => refresh(&server, &tokens).await,
        2 => logout(&server, &tokens).await,
        _ => end(&server, &id, &tokens).await,
    };
    for number in 0..4 {
        fixture.store.fail_next_begin();
        let reply = call(number).await;
        assert_code(&reply, 503, "SERVICE_UNAVAILABLE");
        assert_eq!(reply.header("retry-after"), Some("5"));
        // Nothing was changed, so that every one of them can still succeed.
        fixture
            .store
            .lose_next_commit(CommitFault::LostBeforeStoring);
        let reply = call(number).await;
        assert_code(&reply, 503, "COMMIT_OUTCOME_UNKNOWN");
        assert_eq!(reply.header("retry-after"), None);
    }
    fixture.store.fail_operation_after(0);
    let reply = list(&server, "", &tokens).await;
    assert_code(&reply, 503, "SERVICE_UNAVAILABLE");
}

#[tokio::test]
async fn sessions_need_a_token_of_a_live_session() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let first = registered(&server).await;
    let second = login(&server, EMAIL, PASSWORD).await.json()["tokens"].clone();
    let id = session_of(&fixture, &first).1.to_string();
    let own = session_of(&fixture, &second).1.to_string();
    let requests = [
        ("post", LOGOUT, format!("POST {LOGOUT}")),
        ("get", SESSIONS, format!("GET {SESSIONS}")),
        ("delete", SESSION, format!("DELETE {SESSIONS}/{id}")),
    ];
    let access = second["access_token"].as_str().unwrap();
    let bearer = format!("Bearer {access}");
    let refresh_token = format!("Bearer {}", second["refresh_token"].as_str().unwrap());
    for (method, path, first) in &requests {
        for headers in [
            vec![],
            vec![("Authorization", access)],
            vec![("Authorization", refresh_token.as_str())],
            vec![("Authorization", bearer.as_str()); 2],
        ] {
            let reply = server.send(first, &headers, "").await;
            check(method, path, &reply);
            assert_code(&reply, 401, "UNAUTHENTICATED");
        }
    }
    assert_eq!(end(&server, &own, &second).await.status, 204);
    // The token is genuine, but its session has ended.
    let reply = list(&server, "", &second).await;
    assert_code(&reply, 401, "UNAUTHENTICATED");
    let reply = end(&server, &id, &second).await;
    assert_code(&reply, 401, "UNAUTHENTICATED");
    assert_eq!(logout(&server, &second).await.status, 204);
    assert_eq!(list(&server, "", &first).await.status, 200);

    fixture.clock.set(at(0) + ACCESS_TOKEN_LIFETIME);
    for reply in [
        logout(&server, &first).await,
        list(&server, "", &first).await,
        end(&server, &id, &first).await,
    ] {
        assert_code(&reply, 401, "TOKEN_EXPIRED");
    }
}

#[tokio::test]
async fn whatever_is_not_an_own_session_is_not_found() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let own = registered(&server).await;
    let reply = register(&server, &valid("ravi@example.com")).await;
    let foreign = session_of(&fixture, &reply.json()["tokens"]).1;
    let unknown = "0193f2a4-0000-7000-8000-000000000001";
    let mut answers = Vec::new();
    for id in [&foreign.to_string(), unknown, "x", "%00", "%ff"] {
        let reply = end(&server, id, &own).await;
        assert_code(&reply, 404, "NOT_FOUND");
        let mut answer = reply.json();
        answer["request_id"].take();
        answers.push(answer);
    }
    assert!(answers.iter().all(|answer| *answer == answers[0]));
    assert!(fixture.store.session(foreign).unwrap().end.is_none());
}

#[tokio::test]
async fn the_list_is_read_page_after_page() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let tokens = registered(&server).await;
    let (user, own) = session_of(&fixture, &tokens);
    let samples = Samples::default();
    let hash = fixture.store.password_hash(user).unwrap();
    for _ in 0..204 {
        let session = NewSession {
            expires_at: at(0) + SESSION_LIFETIME,
            ..samples.session()
        };
        let started = fixture.store.start(user, &hash, &session).await;
        assert_eq!(started, Ok(SessionStart::Started));
    }
    for (first, limit, pages) in [("", 50, 5), ("?limit=200", 200, 2), ("?limit=103", 103, 2)] {
        let (mut query, mut ids, mut current) = (first.to_owned(), Vec::new(), Vec::new());
        for page in 1..=pages {
            let answer = list(&server, &query, &tokens).await.json();
            assert_eq!(answer["page"]["limit"], limit);
            for session in answer["data"].as_array().unwrap() {
                ids.push(session["id"].as_str().unwrap().to_owned());
                if session["is_current"] == true {
                    current.push(session["id"].clone());
                }
            }
            let cursor = &answer["page"]["next_cursor"];
            assert_eq!(cursor.is_null(), page == pages, "{first} {page}");
            if let Some(cursor) = cursor.as_str() {
                query = format!("?cursor={cursor}&limit={limit}");
            }
        }
        assert_eq!((ids.len(), current), (205, vec![json!(own.to_string())]));
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 205);
    }
}

#[tokio::test]
async fn a_wrong_page_is_refused_and_not_corrected() {
    let server = Fixture::new().serve().await;
    let tokens = registered(&server).await;
    for (query, fields) in [
        ("?limit=0", vec!["limit"]),
        ("?limit=201", vec!["limit"]),
        ("?limit=ten", vec!["limit"]),
        ("?limit=5&limit=5", vec!["limit"]),
        ("?cursor=", vec!["cursor"]),
        ("?cursor=nonsense", vec!["cursor"]),
        ("?cursor=x&limit=x", vec!["limit", "cursor"]),
    ] {
        let reply = list(&server, query, &tokens).await;
        assert_code(&reply, 422, "VALIDATION_FAILED");
        let errors = fields
            .iter()
            .map(|field| json!({ "field": field, "code": "INVALID" }));
        let errors: Vec<_> = errors.collect();
        assert_eq!(reply.json()["errors"], json!(errors), "{query}");
    }
    let reply = list(&server, "?limit=1&other=%", &tokens).await;
    assert_eq!(reply.status, 200);
}

/// Success, refusals, reuse and an unknown outcome: nothing of the user is in the log, at any
/// level.
#[tokio::test]
async fn the_log_contains_no_secret_of_a_session() {
    record();
    let fixture = Fixture::new();
    let server = fixture.serve_to("198.51.100.77").await;
    let mut body = valid("private-value@example.com");
    body["password"] = json!("private-value password");
    body["device_label"] = json!("private-value phone");
    register(&server, &body).await;
    let mut request = json!({
        "email": "private-value@example.com",
        "password": "private-value password",
        "device_label": "private-value tablet",
    });
    let mut replies = vec![post(&server, LOGIN, &request).await];
    let first = replies[0].json()["tokens"].clone();
    request["password"] = json!("private-value guess");
    replies.push(post(&server, LOGIN, &request).await);
    replies.push(list(&server, "?limit=1", &first).await);
    let cursor = replies[2].json()["page"]["next_cursor"].clone();
    let cursor = cursor.as_str().unwrap().to_owned();
    replies.push(list(&server, &format!("?cursor={cursor}"), &first).await);
    replies.push(refresh(&server, &first).await);
    let second = replies[4].json()["tokens"].clone();
    fixture
        .store
        .lose_next_commit(CommitFault::LostBeforeStoring);
    replies.push(refresh(&server, &second).await);
    fixture
        .store
        .lose_next_commit(CommitFault::LostBeforeStoring);
    replies.push(refresh(&server, &first).await);
    replies.push(refresh(&server, &first).await);
    let id = session_of(&fixture, &first).1.to_string();
    replies.push(end(&server, &id, &first).await);
    replies.push(logout(&server, &first).await);
    for reply in &replies {
        assert!(!lines_of(reply.request_id()).await.is_empty());
    }
    // The operator learns that it happened, and that once it could not be stored.
    for (reply, expected) in [
        (&replies[6], "a session may still be live"),
        (&replies[7], "a refresh token was used twice"),
    ] {
        let lines = lines_of(reply.request_id()).await;
        let is_said = |line: &Value| {
            let message = line["message"].as_str().unwrap_or("");
            message.starts_with(expected)
        };
        assert_eq!(lines.iter().filter(|line| is_said(line)).count(), 1);
    }
    let mut secrets = vec!["private-value".to_owned(), "198.51.100.77".to_owned()];
    secrets.extend([cursor, id]);
    for tokens in [first, second] {
        for name in ["access_token", "refresh_token"] {
            secrets.push(tokens[name].as_str().unwrap().to_owned());
        }
    }
    let ids: Vec<_> = replies.iter().map(Reply::request_id).collect();
    let text = text();
    let own = text
        .lines()
        .filter(|line| ids.iter().any(|id| line.contains(id)));
    for line in own {
        for secret in &secrets {
            assert!(!line.contains(secret), "{secret}: {line}");
        }
    }
}
