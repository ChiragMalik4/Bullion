//! Deleting the own user over HTTP. What is deleted is tested in `application` and
//! `infrastructure`; here it is what the client sees, and in which order it is decided.

use std::time::Duration;

use application::test_support::fakes::CommitFault;
use application::test_support::samples::at;
use application::{DeletionError, FieldError, FieldProblem, RequestField, TooMany};
use domain::policy::ACCESS_TOKEN_LIFETIME;
use serde_json::{Value, json};

use super::Fixture;
use super::auth::{assert_code, register, valid};
use super::client::{Reply, Server};
use super::log::{lines_of, record, text};
use super::openapi::{assert_described, document};
use super::problem::{JSON, assert_problem};
use super::sessions::{
    EMAIL, PASSWORD, check, login, next_minute, refresh, session_of, with_token,
};
use crate::problem::{InvalidField, InvalidFieldCode, ProblemCode, Refusal};

const ME: &str = "/api/v1/me";
const OTHER: &str = "ravi@example.com";
const WRONG: &str = "not the right secret";

fn bearer(tokens: &Value) -> String {
    format!("Bearer {}", tokens["access_token"].as_str().unwrap())
}

/// Sends exactly this and checks that the contract describes the answer.
async fn send(server: &Server, headers: &[(&str, &str)], body: &str) -> Reply {
    let reply = server.send(&format!("DELETE {ME}"), headers, body).await;
    if reply.status == 400 {
        // Described without the request ID, which only one of its two forms has.
        let document = document();
        let mut response = document["components"]["responses"]["BadRequest"].clone();
        response["headers"] = json!({
            "X-Request-Id": { "$ref": "#/components/headers/RequestId" }
        });
        assert_described(&document, &response, &reply);
    } else {
        check("delete", ME, &reply);
    }
    reply
}

async fn delete_with(server: &Server, tokens: &Value, body: &str) -> Reply {
    let (bearer, length) = (bearer(tokens), body.len().to_string());
    let headers = [
        JSON,
        ("Content-Length", length.as_str()),
        ("Authorization", bearer.as_str()),
    ];
    send(server, &headers, body).await
}

async fn delete(server: &Server, tokens: &Value, password: &str) -> Reply {
    let body = json!({ "password": password }).to_string();
    delete_with(server, tokens, &body).await
}

async fn me(server: &Server, tokens: &Value) -> Reply {
    let reply = with_token(server, &format!("GET {ME}"), tokens).await;
    check("get", ME, &reply);
    reply
}

async fn registered(server: &Server, email: &str) -> Value {
    register(server, &valid(email)).await.json()["tokens"].clone()
}

/// Whether the user of these tokens is stored.
fn exists(fixture: &Fixture, tokens: &Value) -> bool {
    let (user, _) = session_of(fixture, tokens);
    fixture.store.password_hash(user).is_some()
}

#[tokio::test]
async fn the_right_password_deletes_the_user_of_the_token_and_nobody_else() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let first = registered(&server, EMAIL).await;
    let second = login(&server, EMAIL, PASSWORD).await.json()["tokens"].clone();
    let other = registered(&server, OTHER).await;
    let profile = me(&server, &other).await.json();

    let reply = delete(&server, &first, PASSWORD).await;
    assert_eq!((reply.status, reply.body.as_str()), (204, ""));
    assert_eq!(reply.header("content-type"), None);
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    assert!(!exists(&fixture, &first));

    for tokens in [&first, &second] {
        for reply in [
            me(&server, tokens).await,
            refresh(&server, tokens).await,
            delete(&server, tokens, PASSWORD).await,
        ] {
            assert_code(&reply, 401, "UNAUTHENTICATED");
        }
    }
    let reply = login(&server, EMAIL, PASSWORD).await;
    assert_code(&reply, 401, "INVALID_CREDENTIALS");
    assert_eq!(me(&server, &other).await.json(), profile);
    assert_eq!(refresh(&server, &other).await.status, 200);
}

/// Every request has all the faults of the later ones, too.
#[tokio::test]
async fn the_first_fault_decides() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let tokens = registered(&server, EMAIL).await;
    let own = bearer(&tokens);
    let text = ("Content-Type", "text/plain");
    let too_long = ("Content-Length", "65537");

    for headers in [
        vec![text, too_long],
        vec![
            text,
            too_long,
            ("Authorization", own.as_str()),
            ("Authorization", own.as_str()),
        ],
        vec![text, too_long, ("Authorization", "Bearer nonsense")],
    ] {
        let reply = send(&server, &headers, "").await;
        assert_code(&reply, 401, "UNAUTHENTICATED");
        assert_eq!(reply.header("www-authenticate"), Some("Bearer"));
    }
    let authorization = ("Authorization", own.as_str());
    let reply = send(&server, &[text, too_long, authorization], "").await;
    assert_code(&reply, 415, "UNSUPPORTED_MEDIA_TYPE");
    let reply = send(&server, &[JSON, too_long, authorization], "").await;
    assert_code(&reply, 413, "PAYLOAD_TOO_LARGE");
    for malformed in [
        "",
        "{",
        "[]",
        r#"{"password":5}"#,
        r#"{"password":"a","password":"b"}"#,
    ] {
        let reply = delete_with(&server, &tokens, malformed).await;
        assert_code(&reply, 400, "MALFORMED_REQUEST");
    }

    // Before the token expires, as only a valid one says whose it is.
    let (user, _) = session_of(&fixture, &tokens);
    fixture.clock.set(at(0) + ACCESS_TOKEN_LIFETIME);
    let reply = send(&server, &[text, too_long, authorization], "").await;
    assert_code(&reply, 401, "TOKEN_EXPIRED");
    assert!(fixture.store.password_hash(user).is_some());
}

/// More often than a password may be wrong, so none of it counts.
#[tokio::test]
async fn a_missing_or_too_long_password_is_named_and_does_not_count() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let tokens = registered(&server, EMAIL).await;
    for (body, code) in [
        (json!({}), "REQUIRED"),
        (json!({ "password": null }), "REQUIRED"),
        (json!({ "email": EMAIL }), "REQUIRED"),
        (json!({ "password": "x".repeat(129) }), "TOO_LONG"),
        (json!({ "password": "\u{e4}".repeat(129) }), "TOO_LONG"),
        (json!({ "password": "x".repeat(3_000) }), "TOO_LONG"),
    ] {
        let reply = delete_with(&server, &tokens, &body.to_string()).await;
        assert_code(&reply, 422, "VALIDATION_FAILED");
        let errors = json!([{ "field": "password", "code": code }]);
        assert_eq!(reply.json()["errors"], errors);
    }
    assert_eq!(delete(&server, &tokens, PASSWORD).await.status, 204);
}

/// Nothing tells them apart. The rules for new passwords do not apply.
#[tokio::test]
async fn every_wrong_password_gets_the_same_answer() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let tokens = registered(&server, EMAIL).await;
    for wrong in [WRONG, "", "short", &"x".repeat(128)] {
        let reply = delete(&server, &tokens, wrong).await;
        let detail = Some("The password is not the current one.");
        assert_problem(&reply, 422, "PASSWORD_INCORRECT", "Wrong password", detail);
        assert_eq!(reply.header("www-authenticate"), None);
        assert_eq!(reply.header("retry-after"), None);
    }
    assert!(exists(&fixture, &tokens));
    // The session is as good as before.
    assert_eq!(me(&server, &tokens).await.status, 200);
}

#[tokio::test]
async fn the_body_cannot_name_another_user() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let own = registered(&server, EMAIL).await;
    let other = registered(&server, OTHER).await;
    let id = session_of(&fixture, &other).0.to_string();
    let body = json!({ "email": OTHER, "user_id": id, "id": id, "password": PASSWORD });
    let reply = delete_with(&server, &own, &body.to_string()).await;
    assert_eq!(reply.status, 204);
    assert!(!exists(&fixture, &own));
    assert!(exists(&fixture, &other));
}

/// The access token is still genuine. The password is checked first (M7-4).
#[tokio::test]
async fn an_ended_session_deletes_nobody() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let first = registered(&server, EMAIL).await;
    let second = login(&server, EMAIL, PASSWORD).await.json()["tokens"].clone();
    let reply = with_token(&server, "POST /api/v1/auth/logout", &first).await;
    assert_eq!(reply.status, 204);

    let reply = delete(&server, &first, WRONG).await;
    assert_code(&reply, 422, "PASSWORD_INCORRECT");
    let reply = delete(&server, &first, PASSWORD).await;
    let (title, detail) = ("Not signed in", "A valid token is needed.");
    assert_problem(&reply, 401, "UNAUTHENTICATED", title, Some(detail));
    assert_eq!(reply.header("www-authenticate"), Some("Bearer"));
    assert!(exists(&fixture, &first));

    assert_eq!(delete(&server, &second, PASSWORD).await.status, 204);
    assert!(!exists(&fixture, &first));
}

#[tokio::test]
async fn login_and_deletion_share_one_allowance() {
    for (deletions, logins) in [(5, 0), (0, 5), (3, 2)] {
        let fixture = Fixture::new();
        let server = fixture.serve().await;
        let tokens = registered(&server, EMAIL).await;
        for _ in 0..deletions {
            let reply = delete(&server, &tokens, WRONG).await;
            assert_code(&reply, 422, "PASSWORD_INCORRECT");
        }
        for _ in 0..logins {
            let reply = login(&server, EMAIL, WRONG).await;
            assert_code(&reply, 401, "INVALID_CREDENTIALS");
        }
        next_minute(&fixture);
        for reply in [
            login(&server, EMAIL, PASSWORD).await,
            delete(&server, &tokens, PASSWORD).await,
        ] {
            assert_code(&reply, 429, "RATE_LIMITED");
            // The first failure was a minute ago.
            assert_eq!(reply.header("retry-after"), Some("840"));
        }
        assert!(exists(&fixture, &tokens));
        // It is the allowance of this network only.
        let elsewhere = fixture.serve_to("192.0.2.7").await;
        assert_eq!(delete(&elsewhere, &tokens, PASSWORD).await.status, 204);
    }
}

#[tokio::test]
async fn a_deletion_counts_as_a_request_of_the_user_and_not_of_the_network() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let tokens = registered(&server, EMAIL).await;
    // More than a network may send to the endpoints without a token.
    for _ in 0..11 {
        let reply = delete_with(&server, &tokens, "{}").await;
        assert_code(&reply, 422, "VALIDATION_FAILED");
    }
    // The registration was the first of ten.
    for _ in 0..9 {
        assert_eq!(login(&server, EMAIL, PASSWORD).await.status, 200);
    }
    let reply = login(&server, EMAIL, PASSWORD).await;
    assert_code(&reply, 429, "RATE_LIMITED");

    let header = bearer(&tokens);
    for _ in 11..300 {
        let first = format!("GET {ME}");
        let reply = server.send(&first, &[("Authorization", &header)], "").await;
        assert_eq!(reply.status, 200);
    }
    let reply = delete(&server, &tokens, PASSWORD).await;
    assert_code(&reply, 429, "RATE_LIMITED");
    assert!(reply.header("retry-after").is_some());
    assert!(exists(&fixture, &tokens));
    next_minute(&fixture);
    assert_eq!(delete(&server, &tokens, PASSWORD).await.status, 204);
}

#[tokio::test]
async fn a_lost_database_and_an_unknown_outcome_are_told_apart() {
    const NOTHING: &str = "Nothing was changed. Try again later.";
    const UNKNOWN: &str =
        "It is not known whether the change was stored. Do not repeat it blindly.";
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let tokens = registered(&server, EMAIL).await;
    // Once when the user is read, and once when they are deleted.
    for number in 0..2 {
        match number {
            0 => fixture.store.fail_operation_after(0),
            _ => fixture.store.fail_next_begin(),
        }
        let reply = delete(&server, &tokens, PASSWORD).await;
        let title = "Service unavailable";
        assert_problem(&reply, 503, "SERVICE_UNAVAILABLE", title, Some(NOTHING));
        assert_eq!(reply.header("retry-after"), Some("5"));
        assert!(exists(&fixture, &tokens));
    }
    for (fault, is_deleted) in [
        (CommitFault::LostBeforeStoring, false),
        (CommitFault::LostAfterStoring, true),
    ] {
        fixture.store.lose_next_commit(fault);
        let reply = delete(&server, &tokens, PASSWORD).await;
        let title = "Outcome unknown";
        assert_problem(&reply, 503, "COMMIT_OUTCOME_UNKNOWN", title, Some(UNKNOWN));
        assert_eq!(reply.header("retry-after"), None);
        // A second attempt by the server would have deleted the user.
        assert_eq!(exists(&fixture, &tokens), !is_deleted);
        // What a client is told to do.
        let reply = me(&server, &tokens).await;
        if is_deleted {
            assert_code(&reply, 401, "UNAUTHENTICATED");
        } else {
            assert_eq!(reply.status, 200);
        }
    }
}

/// Also those that the fakes cannot cause.
#[test]
fn every_reason_has_its_own_answer() {
    let invalid = FieldError {
        field: RequestField::Password,
        problem: FieldProblem::Required,
    };
    let named = InvalidField {
        field: "password",
        code: InvalidFieldCode::Required,
    };
    let too_many = || TooMany {
        retry_after: Duration::from_secs(7),
    };
    for (error, expected) in [
        (
            DeletionError::Invalid(vec![invalid]),
            Refusal::invalid(vec![named]),
        ),
        (DeletionError::TooMany(too_many()), too_many().into()),
        (
            DeletionError::WrongPassword,
            ProblemCode::PasswordIncorrect.into(),
        ),
        (
            DeletionError::Unauthenticated,
            ProblemCode::Unauthenticated.into(),
        ),
        (
            DeletionError::Unavailable,
            ProblemCode::ServiceUnavailable.into(),
        ),
        (
            DeletionError::OutcomeUnknown,
            ProblemCode::CommitOutcomeUnknown.into(),
        ),
        (DeletionError::Failed, ProblemCode::Internal.into()),
    ] {
        assert_eq!(Refusal::from(error), expected);
    }
}

#[tokio::test]
async fn without_an_address_nobody_is_deleted() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let tokens = registered(&server, EMAIL).await;
    let without = Server::start(crate::router(fixture.state.clone())).await;
    let reply = delete(&without, &tokens, PASSWORD).await;
    assert_code(&reply, 500, "INTERNAL_ERROR");
    assert!(exists(&fixture, &tokens));
}

/// Success, refusals and an unknown outcome: nothing of the user is in the log, at any level.
#[tokio::test]
async fn the_log_contains_nothing_about_a_deleted_user() {
    record();
    let fixture = Fixture::new();
    let server = fixture.serve_to("198.51.100.88").await;
    let mut body = valid("withheld-value@example.com");
    body["password"] = json!("withheld-value password");
    let tokens = register(&server, &body).await.json()["tokens"].clone();
    let (user, session) = session_of(&fixture, &tokens);
    let mut replies = vec![
        delete(&server, &tokens, "withheld-value guess").await,
        delete_with(&server, &tokens, r#"{"password":"withheld-value""#).await,
    ];
    fixture
        .store
        .lose_next_commit(CommitFault::LostBeforeStoring);
    for _ in 0..3 {
        replies.push(delete(&server, &tokens, "withheld-value password").await);
    }
    let statuses: Vec<_> = replies.iter().map(|reply| reply.status).collect();
    assert_eq!(statuses, [422, 400, 503, 204, 401]);
    for reply in &replies {
        let lines = lines_of(reply.request_id()).await;
        let last = lines.last().unwrap();
        let shown = (&last["span"]["method"], &last["span"]["route"]);
        assert_eq!(shown, (&json!("DELETE"), &json!(ME)));
        assert_eq!(last["status"], reply.status);
    }
    let mut secrets = vec!["withheld-value".to_owned(), "198.51.100.88".to_owned()];
    for name in ["access_token", "refresh_token"] {
        secrets.push(tokens[name].as_str().unwrap().to_owned());
    }
    let text = text();
    for secret in &secrets {
        assert!(!text.contains(secret), "{secret}");
    }
    // Other tests use the same IDs, so only the own lines count.
    let ids: Vec<_> = replies.iter().map(Reply::request_id).collect();
    let own = text
        .lines()
        .filter(|line| ids.iter().any(|id| line.contains(id)));
    for line in own {
        for id in [user.to_string(), session.to_string()] {
            assert!(!line.contains(&id), "{id}: {line}");
        }
    }
}
