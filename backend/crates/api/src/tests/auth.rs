//! Registration and `/me` over HTTP. What is stored is tested in `application` and
//! `infrastructure`; here it is what the client sees.

use std::time::Duration;

use application::ports::AccessTokens as _;
use application::test_support::fakes::CommitFault;
use application::test_support::samples::{Samples, at};
use domain::policy::ACCESS_TOKEN_LIFETIME;
use domain::{AccessClaims, NOTICE_VERSION, SessionId, TokenId, UserId};
use serde_json::{Value, json};

use super::Fixture;
use super::client::{Reply, Server};
use super::log::{lines_of, record, text};
use super::openapi::{assert_described, document};
use super::problem::{JSON, assert_problem};

const REGISTER: &str = "/api/v1/auth/register";
const ME: &str = "/api/v1/me";

pub(super) fn valid(email: &str) -> Value {
    json!({
        "email": email,
        "password": "a long enough secret",
        "display_name": "Asha",
        "adult_declaration": true,
        "notice_version": NOTICE_VERSION,
    })
}

/// Sends the body and checks that the answer is described.
pub(super) async fn send(server: &Server, headers: &[(&str, &str)], body: &str) -> Reply {
    let length = body.len().to_string();
    let mut all = vec![JSON, ("Content-Length", length.as_str())];
    all.extend_from_slice(headers);
    let reply = server.send(&format!("POST {REGISTER}"), &all, body).await;
    let document = document();
    let responses = &document["paths"][REGISTER]["post"]["responses"];
    let mut response = responses[reply.status.to_string()].clone();
    if reply.status == 400 {
        // Described without the request ID, which only one of its two forms has.
        let name = response["$ref"].as_str().unwrap().trim_start_matches('#');
        response = document.pointer(name).unwrap().clone();
        response["headers"] = json!({
            "X-Request-Id": { "$ref": "#/components/headers/RequestId" }
        });
    }
    assert_described(&document, &response, &reply);
    reply
}

pub(super) async fn register(server: &Server, body: &Value) -> Reply {
    send(server, &[], &body.to_string()).await
}

async fn me(server: &Server, headers: &[(&str, &str)]) -> Reply {
    let reply = server.send(&format!("GET {ME}"), headers, "").await;
    let document = document();
    let responses = &document["paths"][ME]["get"]["responses"];
    let response = &responses[reply.status.to_string()];
    assert_described(&document, response, &reply);
    reply
}

pub(super) fn assert_code(reply: &Reply, status: u16, code: &str) {
    let found = (reply.status, reply.json()["code"].clone());
    assert_eq!(found, (status, json!(code)), "{}", reply.body);
}

#[tokio::test]
async fn a_new_user_is_signed_in_and_can_ask_who_they_are() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let body = valid("Asha@Example.com").to_string();
    let reply = send(&server, &[("X-Request-Id", "my-registration")], &body).await;
    assert_eq!(reply.status, 201);
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    let answer = reply.json();
    let stored = fixture.store.registered();
    let [stored] = &stored[..] else {
        panic!("not exactly one user");
    };
    let user = json!({
        "id": stored.user.id.to_string(),
        "email": "Asha@Example.com",
        "email_verified": false,
        "display_name": "Asha",
        "created_at": answer["user"]["created_at"],
    });
    assert_eq!(answer["user"], user);
    let created_at = answer["user"]["created_at"].as_str().unwrap();
    assert!(
        created_at.ends_with('Z') && created_at.contains('T'),
        "{created_at}"
    );
    assert_eq!(answer["tokens"]["token_type"], "Bearer");
    let refresh_token = answer["tokens"]["refresh_token"].as_str().unwrap();
    assert_eq!(refresh_token.len(), 43);
    // The entry in the audit log leads to the request.
    assert_eq!(stored.records[0].request_id, "my-registration");

    let token = answer["tokens"]["access_token"].as_str().unwrap();
    for scheme in ["Bearer", "bearer", "BEARER"] {
        let reply = me(&server, &[("Authorization", &format!("{scheme} {token}"))]).await;
        assert_eq!((reply.status, reply.json()), (200, user.clone()));
        assert_eq!(reply.header("cache-control"), Some("no-store"));
    }
}

#[tokio::test]
async fn a_missing_name_stays_missing() {
    let server = Fixture::new().serve().await;
    let mut body = valid("asha@example.com");
    body.as_object_mut().unwrap().remove("display_name");
    let reply = register(&server, &body).await;
    assert_eq!(reply.status, 201);
    assert!(reply.json()["user"].get("display_name").is_none());
}

#[tokio::test]
async fn every_wrong_field_is_named() {
    let server = Fixture::new().serve().await;
    let error = |field: &str, code: &str| json!({ "field": field, "code": code });
    let wrong = json!({
        "email": "asha", "password": "short", "display_name": "", "adult_declaration": false,
        "notice_version": "draft-0",
    });
    for (body, errors) in [
        (
            json!({}),
            json!([
                error("email", "REQUIRED"),
                error("password", "REQUIRED"),
                error("adult_declaration", "REQUIRED"),
                error("notice_version", "REQUIRED"),
            ]),
        ),
        (
            wrong,
            json!([
                error("email", "INVALID"),
                error("password", "TOO_SHORT"),
                error("display_name", "INVALID"),
                error("adult_declaration", "MUST_BE_TRUE"),
                error("notice_version", "NOT_CURRENT"),
            ]),
        ),
    ] {
        let reply = register(&server, &body).await;
        assert_code(&reply, 422, "VALIDATION_FAILED");
        assert_eq!(reply.json()["errors"], errors);
        assert_eq!(
            reply.header("content-type"),
            Some("application/problem+json")
        );
    }
    for (password, code) in [
        ("x".repeat(129), "TOO_LONG"),
        ("passwordpassword".into(), "TOO_COMMON"),
    ] {
        let mut body = valid("asha@example.com");
        body["password"] = json!(password);
        let reply = register(&server, &body).await;
        assert_eq!(reply.json()["errors"], json!([error("password", code)]));
        assert!(!reply.body.contains(&password));
    }
}

#[tokio::test]
async fn a_body_with_another_form_is_malformed() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let twice = r#"{"email":"a@example.com","email":"b@example.com"}"#;
    for wrong in [
        "",
        "[1]",
        r#"{"email":7}"#,
        r#"{"adult_declaration":"true"}"#,
        twice,
    ] {
        let reply = send(&server, &[], wrong).await;
        let detail = Some("The request could not be read.");
        assert_problem(
            &reply,
            400,
            "MALFORMED_REQUEST",
            "Malformed request",
            detail,
        );
    }
    assert!(fixture.store.registered().is_empty());
}

#[tokio::test]
async fn an_address_in_use_is_a_conflict() {
    let server = Fixture::new().serve().await;
    assert_eq!(
        register(&server, &valid("asha@example.com")).await.status,
        201
    );
    let reply = register(&server, &valid("ASHA@example.com")).await;
    let (code, title) = (
        "EMAIL_ALREADY_REGISTERED",
        "Email address already registered",
    );
    let detail = Some("There is already a user with this address.");
    assert_problem(&reply, 409, code, title, detail);
    assert_eq!(reply.header("retry-after"), None);
}

/// Whoever may not know the address learns it only from `409`, never from another error.
#[tokio::test]
async fn other_errors_say_nothing_about_an_address() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    register(&server, &valid("known@example.com")).await;
    let mut answers = Vec::new();
    for email in ["known@example.com", "other@example.com"] {
        let mut wrong = valid(email);
        wrong["notice_version"] = json!("draft-0");
        let malformed = format!(r#"{{"email":"{email}""#);
        let mut seen = Vec::new();
        for reply in [
            register(&server, &wrong).await,
            send(&server, &[], &malformed).await,
        ] {
            let mut body = reply.json();
            body["request_id"].take();
            seen.push((reply.status, body));
        }
        answers.push(seen);
    }
    assert_eq!(answers[0], answers[1]);
}

#[tokio::test]
async fn a_failure_says_whether_something_may_be_stored() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    fixture.store.fail_next_begin();
    let reply = register(&server, &valid("asha@example.com")).await;
    assert_code(&reply, 503, "SERVICE_UNAVAILABLE");
    assert_eq!(reply.header("retry-after"), Some("5"));

    fixture
        .store
        .lose_next_commit(CommitFault::LostAfterStoring);
    let reply = register(&server, &valid("asha@example.com")).await;
    assert_code(&reply, 503, "COMMIT_OUTCOME_UNKNOWN");
    // Nothing invites an automatic repetition.
    assert_eq!(reply.header("retry-after"), None);
    let reply = register(&server, &valid("asha@example.com")).await;
    assert_code(&reply, 409, "EMAIL_ALREADY_REGISTERED");
}

#[tokio::test]
async fn registrations_are_limited_by_the_address_of_the_connection() {
    let fixture = Fixture::new();
    let server = fixture.serve_to("192.0.2.1").await;
    // Whatever the outcome.
    for count in 0..10 {
        let reply = register(&server, &json!({})).await;
        assert_eq!(reply.status, 422, "{count}");
    }
    // Decided before the body: this one never arrives, and is too large.
    let announced = [JSON, ("Content-Length", "1000000")];
    let first = server
        .send(&format!("POST {REGISTER}"), &announced, "")
        .await;
    assert_problem(
        &first,
        429,
        "RATE_LIMITED",
        "Too many requests",
        Some("Wait before you try again."),
    );
    let wait: u64 = first.header("retry-after").unwrap().parse().unwrap();
    assert!((1..=60).contains(&wait), "{wait}");
    // A header cannot pretend another address.
    for header in [
        "X-Forwarded-For",
        "Forwarded",
        "X-Real-IP",
        "CF-Connecting-IP",
    ] {
        let value = if header == "Forwarded" {
            "for=198.51.100.7"
        } else {
            "198.51.100.7"
        };
        let reply = send(&server, &[(header, value)], "{}").await;
        assert_code(&reply, 429, "RATE_LIMITED");
    }
    // Neither another address nor another endpoint is affected.
    let other = fixture.serve_to("192.0.2.2").await;
    assert_eq!(register(&other, &json!({})).await.status, 422);
    assert_eq!(server.get("/health").await.status, 200);
    fixture.time.advance(Duration::from_secs(wait));
    assert_eq!(register(&server, &json!({})).await.status, 422);
}

/// A customer has at least a whole /64 network of IPv6.
#[tokio::test]
async fn an_ipv6_network_counts_as_one_client() {
    let fixture = Fixture::new();
    let first = fixture.serve_to("2001:db8:1:2::1").await;
    let second = fixture.serve_to("2001:db8:1:2:ffff::9").await;
    let foreign = fixture.serve_to("2001:db8:1:3::1").await;
    for _ in 0..5 {
        assert_eq!(register(&first, &json!({})).await.status, 422);
        assert_eq!(register(&second, &json!({})).await.status, 422);
    }
    assert_eq!(register(&first, &json!({})).await.status, 429);
    assert_eq!(register(&second, &json!({})).await.status, 429);
    assert_eq!(register(&foreign, &json!({})).await.status, 422);
}

/// A server that forgot to pass the address on must not count everybody as one client, nor
/// nobody at all.
#[tokio::test]
async fn without_an_address_nothing_is_accepted() {
    let fixture = Fixture::new();
    let server = Server::start(crate::router(fixture.state.clone())).await;
    let reply = register(&server, &valid("asha@example.com")).await;
    assert_code(&reply, 500, "INTERNAL_ERROR");
    assert!(fixture.store.registered().is_empty());
}

fn assert_unauthenticated(reply: &Reply) {
    let detail = Some("A valid token is needed.");
    assert_problem(reply, 401, "UNAUTHENTICATED", "Not signed in", detail);
    assert_eq!(reply.header("www-authenticate"), Some("Bearer"));
}

#[tokio::test]
async fn only_one_valid_bearer_token_is_accepted() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let tokens = register(&server, &valid("asha@example.com")).await.json()["tokens"].clone();
    let access = tokens["access_token"].as_str().unwrap();
    let refresh = tokens["refresh_token"].as_str().unwrap();
    for wrong in [
        String::new(),
        "Bearer".to_owned(),
        "Bearer ".to_owned(),
        access.to_owned(),
        format!("Basic {access}"),
        format!("Bearer  {access}"),
        format!("Bearer {access}x"),
        format!("Bearer {access}, Bearer {access}"),
        format!("Bearer {refresh}"),
        "Bearer é".to_owned(),
    ] {
        assert_unauthenticated(&me(&server, &[("Authorization", &wrong)]).await);
    }
    assert_unauthenticated(&me(&server, &[]).await);
    let once = format!("Bearer {access}");
    let twice = [("Authorization", once.as_str()), ("Authorization", &once)];
    assert_unauthenticated(&me(&server, &twice).await);
    // Not where a log or a proxy would keep it.
    let in_query = server.get(&format!("{ME}?access_token={access}")).await;
    assert_unauthenticated(&in_query);

    // Genuine, but its user does not exist: the same answer.
    let samples = Samples::default();
    let nobody = AccessClaims::new(
        samples.id(UserId::from_uuid),
        samples.id(SessionId::from_uuid),
        samples.id(TokenId::from_uuid),
        at(0),
    );
    let token = fixture.tokens.issue(&nobody);
    let header = format!("Bearer {}", token.reveal());
    assert_unauthenticated(&me(&server, &[("Authorization", &header)]).await);

    fixture.clock.set(at(0) + ACCESS_TOKEN_LIFETIME);
    let reply = me(&server, &[("Authorization", &once)]).await;
    let detail = Some("The access token has expired.");
    assert_problem(&reply, 401, "TOKEN_EXPIRED", "Access token expired", detail);
    assert_eq!(reply.header("www-authenticate"), Some("Bearer"));
}

#[tokio::test]
async fn the_requests_of_a_user_are_limited_and_a_lost_database_is_temporary() {
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let token = async |email| {
        let tokens = register(&server, &valid(email)).await.json()["tokens"].clone();
        format!("Bearer {}", tokens["access_token"].as_str().unwrap())
    };
    let first = token("asha@example.com").await;
    let other = token("ravi@example.com").await;
    fixture.store.fail_operation_after(0);
    let reply = me(&server, &[("Authorization", &first)]).await;
    assert_code(&reply, 503, "SERVICE_UNAVAILABLE");
    assert_eq!(reply.header("retry-after"), Some("5"));
    for _ in 1..300 {
        let header = [("Authorization", first.as_str())];
        let reply = server.send(&format!("GET {ME}"), &header, "").await;
        assert_eq!(reply.status, 200);
    }
    let reply = me(&server, &[("Authorization", &first)]).await;
    assert_code(&reply, 429, "RATE_LIMITED");
    assert!(reply.header("retry-after").is_some());
    assert_eq!(me(&server, &[("Authorization", &other)]).await.status, 200);
}

/// Success, conflict, wrong fields and a lost commit: nothing of the user is in the log, at
/// any level.
#[tokio::test]
async fn the_log_contains_nothing_about_the_user() {
    record();
    let fixture = Fixture::new();
    let server = fixture.serve_to("198.51.100.23").await;
    let mut body = valid("kept-secret@example.com");
    body["password"] = json!("kept-secret password");
    body["display_name"] = json!("kept-secret name");
    let mut ids = Vec::new();
    let mut secrets = vec!["kept-secret".to_owned(), "198.51.100.23".to_owned()];
    let proxy = ("X-Forwarded-For", "198.51.100.99");
    let reply = send(&server, &[proxy], &body.to_string()).await;
    for name in ["access_token", "refresh_token"] {
        let token = reply.json()["tokens"][name].as_str().unwrap().to_owned();
        secrets.push(token);
    }
    let bearer = format!("Bearer {}", secrets[2]);
    ids.push(reply.request_id().to_owned());
    ids.push(register(&server, &body).await.request_id().to_owned());
    fixture
        .store
        .lose_next_commit(CommitFault::LostBeforeStoring);
    body["email"] = json!("kept-secret-2@example.com");
    ids.push(register(&server, &body).await.request_id().to_owned());
    body["email"] = json!("kept-secret");
    ids.push(register(&server, &body).await.request_id().to_owned());
    let reply = me(&server, &[proxy, ("Authorization", &bearer)]).await;
    ids.push(reply.request_id().to_owned());
    for id in &ids {
        assert!(!lines_of(id).await.is_empty());
    }
    let text = text();
    secrets.push("198.51.100.99".to_owned());
    for secret in secrets {
        assert!(!text.contains(&secret), "{secret}");
    }
    // Two requests came with a proxy header, and one warning is enough.
    let warnings = text.lines().filter(|line| {
        line.contains("proxies are not supported") && ids.iter().any(|id| line.contains(id))
    });
    assert_eq!(warnings.count(), 1);
}
