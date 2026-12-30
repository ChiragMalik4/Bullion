//! Verification and reset over HTTP. What is stored is tested in `application` and
//! `infrastructure`; here it is what the client sees, and in which order it is decided.

use std::time::Duration;

use application::ports::{Background as _, VerificationStore as _};
use application::test_support::fakes::{CommitFault, Point};
use application::test_support::samples::{Samples, at};
use domain::UserId;
use domain::policy::{ACCESS_TOKEN_LIFETIME, BACKGROUND_PLACES};
use serde_json::{Value, json};

use super::Fixture;
use super::auth::{assert_code, register, valid};
use super::client::{Reply, Server};
use super::log::{lines_of, record, text};
use super::problem::{JSON, assert_problem};
use super::sessions::{
    EMAIL, PASSWORD, check, list, login, next_minute, post, refresh, session_of,
};

const VERIFY: &str = "/api/v1/auth/verify-email";
const RESEND: &str = "/api/v1/auth/verify-email/resend";
const FORGOT: &str = "/api/v1/auth/password/forgot";
const RESET: &str = "/api/v1/auth/password/reset";
const NEW: &str = "another long secret";
const NOTHING: &str = "Nothing was changed. Try again later.";
const UNKNOWN: &str = "It is not known whether the change was stored. Do not repeat it blindly.";

async fn with_token(server: &Server, path: &str, tokens: &Value, body: &str) -> Reply {
    let token = format!("Bearer {}", tokens["access_token"].as_str().unwrap());
    let length = body.len().to_string();
    let headers = [
        JSON,
        ("Content-Length", length.as_str()),
        ("Authorization", token.as_str()),
    ];
    let reply = server.send(&format!("POST {path}"), &headers, body).await;
    check("post", path, &reply);
    reply
}

async fn verify(server: &Server, tokens: &Value, code: &str) -> Reply {
    let body = json!({ "code": code }).to_string();
    with_token(server, VERIFY, tokens, &body).await
}

async fn resend(server: &Server, tokens: &Value) -> Reply {
    with_token(server, RESEND, tokens, "").await
}

async fn forgot(server: &Server, email: &str) -> Reply {
    post(server, FORGOT, &json!({ "email": email })).await
}

async fn reset(server: &Server, email: &str, code: &str) -> Reply {
    let body = json!({ "email": email, "code": code, "new_password": NEW });
    post(server, RESET, &body).await
}

/// Asha, registered at second 0, with the code of the registration.
async fn registered(fixture: &Fixture, server: &Server) -> (Value, Option<String>) {
    let reply = register(server, &valid(EMAIL)).await;
    assert_eq!(reply.status, 201);
    (reply.json()["tokens"].clone(), emailed(fixture).await)
}

/// Waits for the background, and takes the code of the only email since the last call.
async fn emailed(fixture: &Fixture) -> Option<String> {
    for _ in 0..1_000 {
        let places = (0..BACKGROUND_PLACES).map_while(|_| fixture.background.reserve("idle"));
        if places.collect::<Vec<_>>().len() == BACKGROUND_PLACES {
            let mut emails = fixture.emails.take();
            assert!(emails.len() <= 1);
            return emails.pop().map(|email| email.code.reveal().to_owned());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the background is still busy");
}

fn not(code: &str) -> &'static str {
    if code == "999999" { "888888" } else { "999999" }
}

/// Everything but the ID of the request.
fn anonymous(reply: &Reply) -> (u16, Value, Option<String>) {
    let mut body = Value::Null;
    if !reply.body.is_empty() {
        body = reply.json();
        body["request_id"].take();
    }
    let wait = reply.header("retry-after").map(str::to_owned);
    (reply.status, body, wait)
}

async fn mark_as_verified(fixture: &Fixture, user: UserId) {
    let samples = Samples::default();
    let locked = fixture.store.lock_for_verification(user).await;
    let mut tx = locked.unwrap().unwrap();
    tx.replace_code(&samples.code(0)).await.unwrap();
    tx.confirm_address(&samples.code_record(0)).await.unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn a_user_verifies_their_address() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let (tokens, code) = registered(&fixture, &server).await;
    let code = code.unwrap();
    let reply = verify(&server, &tokens, not(&code)).await;
    let (name, title) = ("CODE_INVALID_OR_EXPIRED", "Code not accepted");
    let detail = Some("The code is wrong or can no longer be used.");
    assert_problem(&reply, 422, name, title, detail);

    // At any time, and whatever the code is, once it is done.
    for code in [&*code, not(&code)] {
        let reply = verify(&server, &tokens, code).await;
        assert_eq!(reply.status, 200);
        assert_eq!(reply.header("cache-control"), Some("no-store"));
        let user = reply.json()["user"].clone();
        assert_eq!(
            (&user["email"], &user["email_verified"]),
            (&json!(EMAIL), &json!(true))
        );
        assert!(!reply.body.contains(&format!("\"{code}\"")));
    }
    let reply = resend(&server, &tokens).await;
    let (name, title) = ("EMAIL_ALREADY_VERIFIED", "Email address already verified");
    let detail = Some("No code is needed for this address.");
    assert_problem(&reply, 409, name, title, detail);
    let user = login(&server, EMAIL, PASSWORD).await.json()["user"].clone();
    assert_eq!(user["email_verified"], true);
}

#[tokio::test]
async fn another_code_replaces_the_first_one() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let (tokens, first) = registered(&fixture, &server).await;
    fixture.clock.set(at(59));
    let reply = resend(&server, &tokens).await;
    let (name, title) = ("CODE_RESEND_TOO_SOON", "Too soon for another code");
    let detail = Some("Wait before you request another code.");
    assert_problem(&reply, 429, name, title, detail);
    assert_eq!(reply.header("retry-after"), Some("1"));

    fixture.clock.set(at(60));
    let reply = resend(&server, &tokens).await;
    assert_eq!(reply.status, 202);
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    let expected = at(120).format(&time::format_description::well_known::Rfc3339);
    let expected = json!({ "resend_available_at": expected.unwrap() });
    assert_eq!(reply.json(), expected);
    let second = emailed(&fixture).await.unwrap();
    let first = first.unwrap();
    assert_code(
        &verify(&server, &tokens, &first).await,
        422,
        "CODE_INVALID_OR_EXPIRED",
    );
    assert_eq!(verify(&server, &tokens, &second).await.status, 200);
}

/// The clock was corrected by two days after the last email.
#[tokio::test]
async fn nobody_is_told_to_wait_longer_than_the_contract_says() {
    let fixture = Fixture::new();
    fixture.clock.set(at(200_000));
    let server = fixture.serve().await;
    register(&server, &valid(EMAIL)).await;
    fixture.clock.set(at(0));
    let tokens = login(&server, EMAIL, PASSWORD).await.json()["tokens"].clone();
    let reply = resend(&server, &tokens).await;
    assert_code(&reply, 429, "CODE_RESEND_TOO_SOON");
    assert_eq!(reply.header("retry-after"), Some("86400"));
}

#[tokio::test]
async fn a_reset_signs_every_device_out_and_nobody_in() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let (first, _) = registered(&fixture, &server).await;
    let second = login(&server, EMAIL, PASSWORD).await.json()["tokens"].clone();
    fixture.clock.set(at(60));
    let reply = forgot(&server, "ASHA@example.com").await;
    assert_eq!((reply.status, reply.body.as_str()), (202, ""));
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    let code = emailed(&fixture).await.unwrap();
    let reply = reset(&server, EMAIL, not(&code)).await;
    assert_code(&reply, 422, "CODE_INVALID_OR_EXPIRED");
    let reply = reset(&server, EMAIL, &code).await;
    assert_eq!((reply.status, reply.body.as_str()), (204, ""));
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    for tokens in [&first, &second] {
        assert_code(&refresh(&server, tokens).await, 401, "UNAUTHENTICATED");
        assert_code(&list(&server, "", tokens).await, 401, "UNAUTHENTICATED");
    }
    next_minute(&fixture);
    let reply = login(&server, EMAIL, PASSWORD).await;
    assert_code(&reply, 401, "INVALID_CREDENTIALS");
    assert_eq!(login(&server, EMAIL, NEW).await.status, 200);
    assert_code(
        &reset(&server, EMAIL, &code).await,
        422,
        "CODE_INVALID_OR_EXPIRED",
    );
}

#[tokio::test]
async fn every_wrong_field_is_named_and_no_attempt_is_counted() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let (tokens, _) = registered(&fixture, &server).await;
    let errors = |fields: &[(&str, &str)]| {
        let errors = fields.iter();
        let errors = errors.map(|(field, code)| json!({ "field": field, "code": code }));
        Value::Array(errors.collect())
    };
    for (body, code) in [
        (json!({}), "REQUIRED"),
        (json!({ "code": "12345" }), "INVALID"),
        (json!({ "code": " 123456" }), "INVALID"),
        (json!({ "code": "12345٣" }), "INVALID"),
    ] {
        let reply = with_token(&server, VERIFY, &tokens, &body.to_string()).await;
        assert_code(&reply, 422, "VALIDATION_FAILED");
        assert_eq!(reply.json()["errors"], errors(&[("code", code)]));
    }
    for (body, code) in [
        (json!({}), "REQUIRED"),
        (json!({ "email": "asha" }), "INVALID"),
    ] {
        let reply = post(&server, FORGOT, &body).await;
        assert_code(&reply, 422, "VALIDATION_FAILED");
        assert_eq!(reply.json()["errors"], errors(&[("email", code)]));
    }
    let wrong = json!({ "email": "asha", "code": "1", "new_password": "short" });
    let own = json!({ "email": EMAIL, "code": "123456", "new_password": "ASHA@example.com" });
    let required = [
        ("email", "REQUIRED"),
        ("code", "REQUIRED"),
        ("new_password", "REQUIRED"),
    ];
    let invalid = [
        ("email", "INVALID"),
        ("code", "INVALID"),
        ("new_password", "TOO_SHORT"),
    ];
    for (body, expected) in [
        (json!({}), &required[..]),
        (wrong, &invalid),
        (own, &[("new_password", "TOO_COMMON")]),
    ] {
        let reply = post(&server, RESET, &body).await;
        assert_code(&reply, 422, "VALIDATION_FAILED");
        assert_eq!(reply.json()["errors"], errors(expected));
    }
    for path in [FORGOT, RESET] {
        // A number is no text, also if it has six digits.
        let body = r#"{"email":"asha@example.com","code":123456}"#;
        let body = if path == FORGOT {
            r#"{"email":7}"#
        } else {
            body
        };
        let length = body.len().to_string();
        let headers = [JSON, ("Content-Length", length.as_str())];
        let reply = server.send(&format!("POST {path}"), &headers, body).await;
        assert_code(&reply, 400, "MALFORMED_REQUEST");
    }
    let (user, _) = session_of(&fixture, &tokens);
    assert!(fixture.store.codes(user).unwrap().wrong.is_empty());
}

/// Section 5 of the plan, "send another code", row after row: each request also deserves
/// every later answer.
#[tokio::test]
async fn the_first_reason_against_another_code_decides() {
    let fixture = Fixture::with_emails(false);
    let server = fixture.serve().await;
    let (tokens, none) = registered(&fixture, &server).await;
    assert_eq!(none, None);
    let (user, _) = session_of(&fixture, &tokens);
    let reply = server.send(&format!("POST {RESEND}"), &[], "").await;
    check("post", RESEND, &reply);
    assert_code(&reply, 401, "UNAUTHENTICATED");
    // The same for a verified user, for one who is gone, and without a database.
    let mut answers = Vec::new();
    for step in 0..3 {
        match step {
            0 => {}
            1 => mark_as_verified(&fixture, user).await,
            _ => fixture.store.remove_user(user),
        }
        fixture.store.fail_next_begin();
        let reply = resend(&server, &tokens).await;
        let detail = Some("This server cannot send emails.");
        assert_problem(
            &reply,
            503,
            "EMAIL_UNAVAILABLE",
            "Emails unavailable",
            detail,
        );
        answers.push(anonymous(&reply));
        // Nobody asked the database: the failure is still to come.
        assert!(fixture.store.lock_for_verification(user).await.is_err());
    }
    assert!(answers.iter().all(|answer| *answer == answers[0]));
    assert_eq!(answers[0].2, None);
    for _ in 3..300 {
        assert_eq!(resend(&server, &tokens).await.status, 503);
    }
    assert_code(&resend(&server, &tokens).await, 429, "RATE_LIMITED");
    fixture
        .clock
        .set(at(0) + ACCESS_TOKEN_LIFETIME + Duration::from_secs(61));
    assert_code(&resend(&server, &tokens).await, 401, "TOKEN_EXPIRED");

    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let (tokens, _) = registered(&fixture, &server).await;
    let (user, _) = session_of(&fixture, &tokens);
    mark_as_verified(&fixture, user).await;
    let places = (0..BACKGROUND_PLACES).map(|_| fixture.background.reserve("test"));
    let places: Vec<_> = places.map(Option::unwrap).collect();
    assert_code(&resend(&server, &tokens).await, 503, "SERVICE_UNAVAILABLE");
    drop(places);
    fixture.store.fail_next_begin();
    let reply = resend(&server, &tokens).await;
    assert_problem(
        &reply,
        503,
        "SERVICE_UNAVAILABLE",
        "Service unavailable",
        Some(NOTHING),
    );
    assert_eq!(reply.header("retry-after"), Some("5"));
    // Also 429 would be right.
    assert_code(
        &resend(&server, &tokens).await,
        409,
        "EMAIL_ALREADY_VERIFIED",
    );
    fixture.store.remove_user(user);
    assert_code(&resend(&server, &tokens).await, 401, "UNAUTHENTICATED");
    assert_code(
        &verify(&server, &tokens, "123456").await,
        401,
        "UNAUTHENTICATED",
    );
    assert_eq!(emailed(&fixture).await, None);
}

/// The same for the two that anybody can use.
#[tokio::test]
async fn the_first_reason_against_a_reset_decides() {
    let fixture = Fixture::with_emails(false);
    let server = fixture.serve_to("192.0.2.1").await;
    registered(&fixture, &server).await;
    let reply = post(&server, FORGOT, &json!({ "email": "asha" })).await;
    assert_code(&reply, 422, "VALIDATION_FAILED");
    let mut answers = Vec::new();
    for email in [EMAIL, "nobody@example.com"] {
        fixture.store.fail_next_begin();
        let reply = forgot(&server, email).await;
        assert_code(&reply, 503, "EMAIL_UNAVAILABLE");
        answers.push(anonymous(&reply));
    }
    assert_eq!(answers[0], answers[1]);
    assert_eq!(answers[0].2, None);
    // The database was not asked: the failure is still to come. A reset needs no sender.
    assert_code(
        &reset(&server, EMAIL, "123456").await,
        503,
        "SERVICE_UNAVAILABLE",
    );
    assert_code(
        &reset(&server, EMAIL, "123456").await,
        422,
        "CODE_INVALID_OR_EXPIRED",
    );
    for _ in 6..10 {
        assert_eq!(forgot(&server, "asha").await.status, 422);
    }
    // Before the body, which never arrives, and the same limit for every endpoint.
    for path in [FORGOT, RESET] {
        let announced = [JSON, ("Content-Length", "1000000")];
        let reply = server.send(&format!("POST {path}"), &announced, "").await;
        check("post", path, &reply);
        assert_code(&reply, 429, "RATE_LIMITED");
        assert!(reply.header("retry-after").is_some());
    }

    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let places = (0..BACKGROUND_PLACES).map(|_| fixture.background.reserve("test"));
    let places: Vec<_> = places.map(Option::unwrap).collect();
    let reply = forgot(&server, EMAIL).await;
    assert_code(&reply, 503, "SERVICE_UNAVAILABLE");
    assert_eq!(reply.header("retry-after"), Some("5"));
    drop(places);
    // Not even that the database is away.
    fixture.store.fail_next_begin();
    assert_eq!(forgot(&server, EMAIL).await.status, 202);
    assert_eq!(emailed(&fixture).await, None);
}

/// No answer differs between an address that is known and one that is not.
#[tokio::test]
async fn nobody_learns_whether_an_address_is_known() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    registered(&fixture, &server).await;
    fixture.clock.set(at(60));
    let mut answers = Vec::new();
    for email in [EMAIL, "nobody@example.com"] {
        next_minute(&fixture);
        let mut seen = vec![anonymous(&forgot(&server, email).await)];
        // The second email in a minute is not sent. Nobody learns that, either.
        seen.push(anonymous(&forgot(&server, email).await));
        let code = emailed(&fixture).await;
        assert_eq!(code.is_some(), email == EMAIL);
        let wrong = not(code.as_deref().unwrap_or("000000"));
        for _ in 0..6 {
            seen.push(anonymous(&reset(&server, email, wrong).await));
        }
        fixture.store.fail_next_begin();
        seen.push(anonymous(&reset(&server, email, wrong).await));
        answers.push(seen);
    }
    assert_eq!(answers[0], answers[1]);
}

#[tokio::test]
async fn an_unknown_outcome_is_never_called_a_success_or_a_wrong_code() {
    for fault in [
        CommitFault::LostBeforeStoring,
        CommitFault::LostAfterStoring,
    ] {
        let fixture = Fixture::new();
        let server = fixture.serve().await;
        let (tokens, code) = registered(&fixture, &server).await;
        let code = code.unwrap();
        let assert_unknown = |reply: &Reply| {
            let (name, title) = ("COMMIT_OUTCOME_UNKNOWN", "Outcome unknown");
            assert_problem(reply, 503, name, title, Some(UNKNOWN));
            assert_eq!(reply.header("retry-after"), None);
        };
        for code in [not(&code), &code] {
            fixture.store.lose_next_commit(fault);
            assert_unknown(&verify(&server, &tokens, code).await);
        }
        fixture.clock.set(at(60));
        assert_eq!(forgot(&server, EMAIL).await.status, 202);
        let code = emailed(&fixture).await.unwrap();
        for code in [not(&code), &code] {
            fixture.store.lose_next_commit(fault);
            assert_unknown(&reset(&server, EMAIL, code).await);
        }

        let fixture = Fixture::new();
        let server = fixture.serve().await;
        let (tokens, _) = registered(&fixture, &server).await;
        fixture.clock.set(at(60));
        fixture.store.lose_next_commit(fault);
        assert_unknown(&resend(&server, &tokens).await);
        fixture.clock.set(at(120));
        fixture.store.lose_next_commit(fault);
        // The client of `forgot` never learns it.
        assert_eq!(forgot(&server, EMAIL).await.status, 202);
        assert_eq!(emailed(&fixture).await, None);
    }
}

/// Cases 6 and 7 of ADR-0010 as the client sees them. A panic of the request is answered with
/// `500`; one of its task never is.
#[tokio::test]
async fn a_panic_is_answered_by_whoever_is_still_there() {
    for (point, for_resend, for_forgot, is_sent) in [
        (Point::BeforeHandover, 500, 500, false),
        (Point::BeforeCommit, 503, 202, false),
        (Point::DuringCommit, 503, 202, false),
        (Point::AfterCommit, 503, 202, false),
        (Point::BeforeSending, 202, 202, false),
        (Point::Sending, 202, 202, true),
        (Point::AfterHandover, 500, 500, true),
    ] {
        let fixture = Fixture::new();
        let server = fixture.serve().await;
        let (tokens, _) = registered(&fixture, &server).await;
        for (time, expected) in [(60, for_resend), (120, for_forgot)] {
            fixture.clock.set(at(time));
            fixture.background.panic_at(point);
            let reply = if time == 60 {
                resend(&server, &tokens).await
            } else {
                forgot(&server, EMAIL).await
            };
            assert_eq!(reply.status, expected, "{point:?}");
            match expected {
                500 => assert_problem(&reply, 500, "INTERNAL_ERROR", "Internal error", None),
                503 => assert_code(&reply, 503, "COMMIT_OUTCOME_UNKNOWN"),
                _ => {}
            }
            assert_eq!(reply.header("retry-after"), None);
            assert_eq!(emailed(&fixture).await.is_some(), is_sent, "{point:?}");
        }
        fixture.background.panic_at(point);
        let reply = register(&server, &valid("ravi@example.com")).await;
        let expected = if for_resend == 202 { 201 } else { for_resend };
        assert_eq!(reply.status, expected, "{point:?}");
        assert_eq!(emailed(&fixture).await.is_some(), is_sent, "{point:?}");
    }
}

/// Success, refusals, panics and unknown outcomes: nothing of the user is in the log, at any
/// level.
#[tokio::test]
async fn the_log_contains_no_code_and_no_address() {
    record();
    let fixture = Fixture::new();
    let server = fixture.serve_to("198.51.100.88").await;
    let email = "covered-value@example.com";
    let mut replies = vec![register(&server, &valid(email)).await];
    let tokens = replies[0].json()["tokens"].clone();
    let mut codes = vec![emailed(&fixture).await.unwrap()];
    replies.push(verify(&server, &tokens, not(&codes[0])).await);
    for (time, point) in [
        (60, None),
        (120, Some(Point::AfterCommit)),
        (3_600, Some(Point::AfterHandover)),
        (3_660, Some(Point::BeforeSending)),
    ] {
        fixture.clock.set(at(time));
        next_minute(&fixture);
        if let Some(point) = point {
            fixture.background.panic_at(point);
        }
        replies.push(forgot(&server, email).await);
        codes.extend(emailed(&fixture).await);
    }
    assert_eq!(codes.len(), 3);
    fixture.clock.set(at(3_720));
    fixture
        .store
        .lose_next_commit(CommitFault::LostBeforeStoring);
    replies.push(forgot(&server, email).await);
    assert_eq!(emailed(&fixture).await, None);
    let body = json!({ "email": email, "code": codes[1], "new_password": "covered-value word" });
    replies.push(post(&server, RESET, &body).await);
    fixture.store.fail_operation_after(1);
    replies.push(post(&server, RESET, &body).await);
    let ids: Vec<_> = replies.iter().map(Reply::request_id).collect();
    for id in &ids {
        assert!(!lines_of(id).await.is_empty());
    }
    let text = text();
    let lines = text.lines();
    let own: Vec<_> = lines
        .filter(|line| ids.iter().any(|id| line.contains(id)))
        .collect();
    for line in own {
        assert!(
            !line.contains("covered-value") && !line.contains("198.51.100.88"),
            "{line}"
        );
        for code in codes.iter().map(String::as_str).chain(["999999", "888888"]) {
            assert!(!line.contains(&format!("\"{code}\"")), "{code}: {line}");
        }
    }
}
