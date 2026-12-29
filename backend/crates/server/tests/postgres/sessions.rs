//! Login and sessions with the real program: real hashes, keys, tokens and database.

use std::net::SocketAddr;
use std::time::Duration;

use serde_json::{Value, json};
use sqlx::PgPool;

use super::auth::{PASSWORD, assert_code, post, registration, status, with_token};
use super::relay::{Line, Relay};
use super::{Db, body};

const EMAIL: &str = "Kept-Secret@Example.com";
const LIST: &str = "GET /api/v1/auth/sessions";

fn login(server: SocketAddr, email: &str, label: &str) -> String {
    let request = json!({ "email": email, "password": PASSWORD, "device_label": label });
    post(server, "/api/v1/auth/login", &request)
}

fn refresh(server: SocketAddr, tokens: &Value) -> String {
    let request = json!({ "refresh_token": tokens["refresh_token"] });
    post(server, "/api/v1/auth/refresh", &request)
}

fn access(tokens: &Value) -> &str {
    tokens["access_token"].as_str().unwrap()
}

/// The tokens of an answer that must be a success.
fn tokens(reply: &str) -> Value {
    assert!(matches!(status(reply), 200 | 201), "{reply}");
    body(reply)["tokens"].clone()
}

/// The labels of a page, with the own session marked, and where the next one starts.
fn list(server: SocketAddr, query: &str, tokens: &Value) -> (Vec<String>, Option<String>) {
    let reply = with_token(server, &format!("{LIST}{query}"), access(tokens));
    assert_eq!(status(&reply), 200, "{reply}");
    let page = body(&reply);
    let sessions = page["data"].as_array().unwrap().iter().map(|session| {
        let label = session["device_label"].as_str().unwrap_or("none");
        let own = if session["is_current"] == true {
            "*"
        } else {
            ""
        };
        format!("{label}{own}")
    });
    let next = page["page"]["next_cursor"].as_str().map(str::to_owned);
    (sessions.collect(), next)
}

/// Two devices of one user, a restart between, and one that signs in again and again.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn two_devices_live_and_end_independently(pool: PgPool) {
    let db = Db::new(pool);
    let trace = [("LOG_LEVEL", "trace"), ("LOG_FORMAT", "json")];
    let server = db.start(&trace);
    let address = server.address();
    let mut request = registration(EMAIL);
    request["device_label"] = json!("Kept-Secret phone");
    let phone = tokens(&post(address, "/api/v1/auth/register", &request));
    // A registration without a label, as clients of M4 send it.
    let other = post(
        address,
        "/api/v1/auth/register",
        &registration("ravi@example.com"),
    );
    let other = tokens(&other);
    assert_eq!(list(address, "", &other).0, ["none*"]);

    let tablet = tokens(&login(
        address,
        "kept-secret@example.com",
        "Kept-Secret tablet",
    ));
    let newest = tokens(&refresh(address, &phone));
    // The login is newer, also after the refresh of the first session.
    let (page, next) = list(address, "?limit=1", &newest);
    assert_eq!(page, ["Kept-Secret tablet"]);
    let next = next.unwrap();
    let last = list(address, &format!("?limit=1&cursor={next}"), &newest);
    assert_eq!(last, (vec!["Kept-Secret phone*".to_owned()], None));
    let mut wrong = json!({ "email": EMAIL, "password": "kept-secret guess" });
    let known = post(address, "/api/v1/auth/login", &wrong);
    wrong["email"] = json!("kept-secret-nobody@example.com");
    let unknown = post(address, "/api/v1/auth/login", &wrong);
    for reply in [&known, &unknown] {
        assert_code(reply, 401, "INVALID_CREDENTIALS");
    }
    let first_log = server.kill();

    // Nothing about sessions is only in memory.
    let server = db.start(&trace);
    let address = server.address();
    let everyone = list(address, "", &tablet).0;
    assert_eq!(everyone, ["Kept-Secret tablet*", "Kept-Secret phone"]);
    let sessions = body(&with_token(address, LIST, access(&tablet)));
    let id = sessions["data"][1]["id"].as_str().unwrap().to_owned();
    let end = format!("DELETE /api/v1/auth/sessions/{id}");
    assert_code(&with_token(address, &end, access(&other)), 404, "NOT_FOUND");
    for _ in 0..2 {
        assert_eq!(status(&with_token(address, &end, access(&tablet))), 204);
    }
    assert_code(&refresh(address, &newest), 401, "UNAUTHENTICATED");
    assert_eq!(list(address, "", &tablet).0, ["Kept-Secret tablet*"]);

    // The token of another user, sent twice, ends only that session.
    let later = tokens(&refresh(address, &other));
    assert_code(&refresh(address, &other), 401, "UNAUTHENTICATED");
    assert_code(&refresh(address, &later), 401, "UNAUTHENTICATED");
    let tablet_again = tokens(&refresh(address, &tablet));
    let logout = "POST /api/v1/auth/logout";
    for _ in 0..2 {
        assert_eq!(
            status(&with_token(address, logout, access(&tablet_again))),
            204
        );
    }
    assert_code(&refresh(address, &tablet_again), 401, "UNAUTHENTICATED");
    let reply = with_token(address, LIST, access(&tablet_again));
    assert_code(&reply, 401, "UNAUTHENTICATED");
    let second_log = server.kill();

    let ends = "SELECT concat_ws(' ', s.device_label, s.revoke_reason, l.action)
                FROM auth_sessions s JOIN audit_log l ON l.session_id = s.id ORDER BY 1";
    let ends = db.column(ends).await;
    assert_eq!(ends.len(), 3, "{ends:?}");
    let hashes = "SELECT encode(token_hash, 'hex') FROM refresh_tokens";
    let hashes = db.column(hashes).await;
    assert_eq!(hashes.len(), 6);

    let mut secrets = vec![next, id];
    secrets.extend(hashes);
    for tokens in [&phone, &newest, &tablet, &tablet_again, &other, &later] {
        for name in ["access_token", "refresh_token"] {
            secrets.push(tokens[name].as_str().unwrap().to_owned());
        }
    }
    assert!(second_log.contains("a refresh token was used twice"));
    for log in [first_log, second_log] {
        let lower = log.to_lowercase();
        assert!(lower.contains("/api/v1/auth/sessions"), "{log}");
        for secret in ["kept-secret", "argon2id", "127.0.0.1"] {
            let found = lower
                .lines()
                .find(|line| line.contains(secret) && line.contains("request_id"));
            assert_eq!(found, None, "{secret}");
        }
        assert!(!lower.contains("kept-secret"));
        for secret in &secrets {
            assert!(!log.contains(secret), "{secret}");
        }
    }
    db.unused().await;
}

/// Both sides of a refresh whose outcome nobody knows. The answer is the same, and the server
/// neither repeats it nor writes anything else.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_refresh_with_an_unknown_outcome_is_not_resolved_by_the_server(pool: PgPool) {
    let db = Db::new(pool);
    let relay = Relay::to(&db.port);
    let server = db.start(&[("DATABASE_PORT", &relay.port)]);
    let address = server.address();
    for (line, email, tokens_after, state) in [
        (Line::LosesCommit, "asha@example.com", "1", "live"),
        (
            Line::LosesAnswer,
            "ravi@example.com",
            "2",
            "ended TOKEN_REUSE",
        ),
    ] {
        let first = post(address, "/api/v1/auth/register", &registration(email));
        let first = tokens(&first);
        relay.set(line);
        let reply = refresh(address, &first);
        assert_code(&reply, 503, "COMMIT_OUTCOME_UNKNOWN");
        assert!(!reply.to_lowercase().contains("retry-after"), "{reply}");
        relay.set(Line::Works);
        // Longer than a repetition would take.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let stored = "SELECT concat(u.email, ' ', count(t.id), ' ', count(s.revoked_at))
                      FROM users u JOIN auth_sessions s ON s.user_id = u.id
                      JOIN refresh_tokens t ON t.session_id = s.id GROUP BY u.email";
        let expected = format!("{email} {tokens_after} 0");
        assert!(db.column(stored).await.contains(&expected), "{line:?}");
        // What a client must never do, and why: here it ends the session if the first try was
        // stored after all.
        let again = refresh(address, &first);
        if state == "live" {
            assert_eq!(status(&again), 200, "{again}");
        } else {
            assert_code(&again, 401, "UNAUTHENTICATED");
        }
        let ends = "SELECT concat(u.email, ' ', s.revoke_reason)
                    FROM users u JOIN auth_sessions s ON s.user_id = u.id";
        let reason = state.strip_prefix("ended ").unwrap_or("");
        let expected = format!("{email} {reason}");
        assert!(db.column(ends).await.contains(&expected), "{line:?}");
        // What it does instead always works.
        assert_eq!(status(&login(address, email, "Phone")), 200);
    }
    server.kill();
    relay.set(Line::Closed);
    db.unused().await;
}

/// A login that was stored although nobody got its tokens can be seen and ended.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_session_without_a_device_can_be_ended(pool: PgPool) {
    let db = Db::new(pool);
    let relay = Relay::to(&db.port);
    let server = db.start(&[("DATABASE_PORT", &relay.port)]);
    let address = server.address();
    let first = post(address, "/api/v1/auth/register", &registration(EMAIL));
    let first = tokens(&first);
    for (line, sessions) in [
        (Line::LosesCommit, vec!["none*"]),
        (Line::LosesAnswer, vec!["Lost", "none*"]),
    ] {
        relay.set(line);
        let reply = login(address, EMAIL, "Lost");
        assert_code(&reply, 503, "COMMIT_OUTCOME_UNKNOWN");
        relay.set(Line::Works);
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(list(address, "", &first).0, sessions, "{line:?}");
    }
    let sessions = body(&with_token(address, LIST, access(&first)));
    let id = sessions["data"][0]["id"].as_str().unwrap();
    let end = format!("DELETE /api/v1/auth/sessions/{id}");
    // Ending can be repeated, whatever became of the first try.
    relay.set(Line::LosesAnswer);
    let reply = with_token(address, &end, access(&first));
    assert_code(&reply, 503, "COMMIT_OUTCOME_UNKNOWN");
    relay.set(Line::Works);
    assert_eq!(status(&with_token(address, &end, access(&first))), 204);
    assert_eq!(list(address, "", &first).0, ["none*"]);
    server.kill();
    relay.set(Line::Closed);
    db.unused().await;
}

/// Several at once with the same token: the contract forbids it, so it must do no harm but to
/// this session.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn of_simultaneous_refreshes_at_most_one_succeeds(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[]);
    let address = server.address();
    let first = post(address, "/api/v1/auth/register", &registration(EMAIL));
    let first = tokens(&first);
    let second = tokens(&login(address, EMAIL, "Tablet"));
    let requests: Vec<_> = (0..6)
        .map(|_| {
            let first = first.clone();
            std::thread::spawn(move || refresh(address, &first))
        })
        .collect();
    let replies = requests.into_iter().map(|request| request.join().unwrap());
    let statuses: Vec<_> = replies.map(|reply| status(&reply)).collect();
    let successes = statuses.iter().filter(|status| **status == 200).count();
    assert_eq!(successes, 1, "{statuses:?}");
    assert_eq!(list(address, "", &second).0, ["Tablet*"]);
    assert_eq!(status(&refresh(address, &second)), 200);
    server.kill();
    db.unused().await;
}
