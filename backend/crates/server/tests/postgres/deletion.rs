//! Deleting the own user with the real program: real hashes, keys, tokens and database.

use std::net::SocketAddr;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sqlx::PgPool;

use super::auth::{PASSWORD, assert_code, post, registration, status, with_token};
use super::common::send;
use super::relay::{Line, Relay};
use super::{Db, body};

const ASHA: &str = "asha@example.com";
const RAVI: &str = "ravi@example.com";
const WRONG: &str = "not the right secret";
const ME: &str = "GET /api/v1/me";
const USERS: &str = "SELECT lower(email) FROM users ORDER BY 1";

fn access(tokens: &Value) -> &str {
    tokens["access_token"].as_str().unwrap()
}

fn register(server: SocketAddr, email: &str) -> Value {
    let reply = post(server, "/api/v1/auth/register", &registration(email));
    assert_eq!(status(&reply), 201, "{reply}");
    body(&reply)
}

fn login(server: SocketAddr, email: &str, password: &str) -> String {
    let request = json!({ "email": email, "password": password });
    post(server, "/api/v1/auth/login", &request)
}

fn refresh(server: SocketAddr, tokens: &Value) -> String {
    let request = json!({ "refresh_token": tokens["refresh_token"] });
    post(server, "/api/v1/auth/refresh", &request)
}

fn me(server: SocketAddr, tokens: &Value) -> String {
    with_token(server, ME, access(tokens))
}

fn delete(server: SocketAddr, tokens: &Value, password: &str) -> String {
    let request = json!({ "password": password }).to_string();
    let (token, length) = (access(tokens), request.len());
    let headers = format!(
        "Authorization: Bearer {token}\r\nContent-Type: application/json\r\n\
         Content-Length: {length}\r\n"
    );
    send(server, "DELETE /api/v1/me", &headers, &request)
}

/// In another thread, because the reply takes long.
fn spawn(server: SocketAddr, tokens: &Value) -> JoinHandle<String> {
    let tokens = tokens.clone();
    thread::spawn(move || delete(server, &tokens, PASSWORD))
}

fn assert_deleted(reply: &str) {
    assert_eq!(status(reply), 204, "{reply}");
    let (head, body) = reply.split_once("\r\n\r\n").unwrap();
    assert_eq!(body, "");
    let head = head.to_lowercase();
    assert!(head.contains("cache-control: no-store"), "{reply}");
    assert!(!head.contains("content-type"), "{reply}");
}

/// Everything that is stored, as text. Which tables belong to a user is tested in
/// `infrastructure`.
async fn stored(db: &Db) -> Vec<String> {
    db.column(
        "SELECT 'user ' || to_jsonb(t)::text FROM users t
         UNION ALL SELECT 'account ' || to_jsonb(t)::text FROM accounts t
         UNION ALL SELECT 'portfolio ' || to_jsonb(t)::text FROM portfolios t
         UNION ALL SELECT 'entry ' || to_jsonb(t)::text FROM cash_ledger_entries t
         UNION ALL SELECT 'watchlist ' || to_jsonb(t)::text FROM watchlists t
         UNION ALL SELECT 'session ' || to_jsonb(t)::text FROM auth_sessions t
         UNION ALL SELECT 'token ' || to_jsonb(t)::text FROM refresh_tokens t
         UNION ALL SELECT 'audit ' || to_jsonb(t)::text FROM audit_log t
         ORDER BY 1",
    )
    .await
}

/// Two devices of one user, another user, and the same address once more.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_user_leaves_and_can_come_back_as_somebody_new(pool: PgPool) {
    const EMAIL: &str = "Kept-Secret@Example.com";
    let db = Db::new(pool);
    let server = db.start(&[("LOG_LEVEL", "trace"), ("LOG_FORMAT", "json")]);
    let address = server.address();
    let other = register(address, RAVI);
    let before = stored(&db).await;
    let first = register(address, EMAIL);
    let old = first["user"]["id"].as_str().unwrap().to_owned();
    let phone = first["tokens"].clone();
    let tablet = body(&login(address, EMAIL, PASSWORD))["tokens"].clone();

    assert_deleted(&delete(address, &tablet, PASSWORD));
    // The audit log keeps that it happened, but not to whom.
    let after = stored(&db).await;
    let (anonymous, rest): (Vec<_>, Vec<_>) = after
        .into_iter()
        .partition(|row| row.starts_with("audit ") && row.contains(r#""actor_user_id": null"#));
    assert_eq!(rest, before);
    for row in &anonymous {
        assert!(row.contains(r#""session_id": null"#), "{row}");
        assert!(row.contains(r#""request_id": null"#), "{row}");
        assert!(!row.contains(&old), "{row}");
    }
    let deletions = anonymous
        .iter()
        .filter(|row| row.contains(r#""action": "ACCOUNT_DELETED""#));
    assert_eq!(deletions.count(), 1, "{anonymous:?}");

    for tokens in [&phone, &tablet] {
        assert_code(&me(address, tokens), 401, "UNAUTHENTICATED");
        assert_code(&refresh(address, tokens), 401, "UNAUTHENTICATED");
    }
    let reply = login(address, EMAIL, PASSWORD);
    assert_code(&reply, 401, "INVALID_CREDENTIALS");

    // Somebody new, whom the old token does not reach.
    let second = register(address, EMAIL);
    assert_ne!(second["user"]["id"], first["user"]["id"]);
    for reply in [me(address, &phone), delete(address, &phone, PASSWORD)] {
        assert_code(&reply, 401, "UNAUTHENTICATED");
    }
    for user in [&second, &other] {
        let reply = me(address, &user["tokens"]);
        assert_eq!((status(&reply), &body(&reply)), (200, &user["user"]));
    }
    let log = server.kill();
    assert!(log.contains(r#""method":"DELETE""#), "{log}");
    let lower = log.to_lowercase();
    for secret in ["kept-secret", "argon2id", &old] {
        assert!(!lower.contains(secret), "{secret}");
    }
    for tokens in [&phone, &tablet] {
        for name in ["access_token", "refresh_token"] {
            assert!(!log.contains(tokens[name].as_str().unwrap()), "{name}");
        }
    }
    db.unused().await;
}

/// Each case has a server of its own, because the counters are only in memory.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn login_and_deletion_share_one_allowance(pool: PgPool) {
    let db = Db::new(pool);
    for (email, deletions, logins) in [(ASHA, 5, 0), (RAVI, 0, 5), ("mira@example.com", 3, 2)] {
        let server = db.start(&[]);
        let address = server.address();
        let tokens = register(address, email)["tokens"].clone();
        for _ in 0..deletions {
            let reply = delete(address, &tokens, WRONG);
            assert_code(&reply, 422, "PASSWORD_INCORRECT");
        }
        for _ in 0..logins {
            let reply = login(address, email, WRONG);
            assert_code(&reply, 401, "INVALID_CREDENTIALS");
        }
        for reply in [
            login(address, email, PASSWORD),
            delete(address, &tokens, PASSWORD),
        ] {
            assert_code(&reply, 429, "RATE_LIMITED");
            assert!(reply.to_lowercase().contains("retry-after: "), "{reply}");
        }
        assert_eq!(status(&me(address, &tokens)), 200);
        server.kill();
    }
    assert_eq!(db.column(USERS).await.len(), 3);
    db.unused().await;
}

/// The client gets the same answer in both cases, and finds out with `GET /me`.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_deletion_with_an_unknown_outcome_is_not_repeated(pool: PgPool) {
    let db = Db::new(pool);
    let relay = Relay::to(&db.port);
    let server = db.start(&[("DATABASE_PORT", &relay.port)]);
    let address = server.address();
    for (line, email, is_deleted) in [
        (Line::LosesCommit, ASHA, false),
        (Line::LosesAnswer, RAVI, true),
    ] {
        let tokens = register(address, email)["tokens"].clone();
        relay.set(line);
        let reply = delete(address, &tokens, PASSWORD);
        assert_code(&reply, 503, "COMMIT_OUTCOME_UNKNOWN");
        assert!(!reply.to_lowercase().contains("retry-after"), "{reply}");
        relay.set(Line::Works);
        // Longer than a repetition would take.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let is_there = db.column(USERS).await.contains(&email.to_owned());
        assert_eq!(is_there, !is_deleted, "{line:?}");
        let (now, again) = (me(address, &tokens), delete(address, &tokens, PASSWORD));
        if is_deleted {
            assert_code(&now, 401, "UNAUTHENTICATED");
            assert_code(&again, 401, "UNAUTHENTICATED");
        } else {
            assert_eq!(status(&now), 200, "{now}");
            assert_deleted(&again);
        }
    }
    assert!(db.column(USERS).await.is_empty());
    server.kill();
    relay.set(Line::Closed);
    db.unused().await;
}

/// The password was right when it was compared, and is not any more.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_password_replaced_meanwhile_deletes_nobody(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[]);
    let address = server.address();
    let tokens = register(address, ASHA)["tokens"].clone();
    register(address, RAVI);

    let mut reset = db.pool.begin().await.unwrap();
    let replace = "UPDATE users SET password_hash =
                       (SELECT password_hash FROM users WHERE email = 'ravi@example.com')
                   WHERE email = 'asha@example.com'";
    sqlx::query(replace).execute(&mut *reset).await.unwrap();
    let deletion = spawn(address, &tokens);
    // For the row of the user, which the other transaction holds.
    let waiting = "SELECT pid::text FROM pg_locks
                   WHERE locktype = 'transactionid' AND NOT granted AND pid IN
                       (SELECT pid FROM pg_stat_activity WHERE datname = current_database())";
    let start = Instant::now();
    while db.column(waiting).await.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(5), "it does not wait");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    reset.commit().await.unwrap();
    let reply = deletion.join().unwrap();
    assert_code(&reply, 422, "PASSWORD_INCORRECT");
    assert_eq!(db.column(USERS).await, [ASHA, RAVI]);
    assert_eq!(status(&me(address, &tokens)), 200);
    server.kill();
    db.unused().await;
}

/// Like an order that takes too long.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_busy_account_is_not_deleted_and_can_be_later(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[]);
    let address = server.address();
    let tokens = register(address, ASHA)["tokens"].clone();
    let before = stored(&db).await;

    let mut order = db.pool.begin().await.unwrap();
    let lock = sqlx::query("SELECT id FROM accounts FOR UPDATE");
    lock.execute(&mut *order).await.unwrap();
    let start = Instant::now();
    let reply = spawn(address, &tokens).join().unwrap();
    assert_code(&reply, 503, "SERVICE_UNAVAILABLE");
    assert!(reply.contains("retry-after: 5\r\n"), "{reply}");
    assert!(start.elapsed() < Duration::from_secs(8));
    order.rollback().await.unwrap();

    assert_eq!(stored(&db).await, before);
    assert_deleted(&delete(address, &tokens, PASSWORD));
    assert!(db.column(USERS).await.is_empty());
    server.kill();
    db.unused().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn one_of_two_deletions_succeeds_and_none_after_a_logout(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[]);
    let address = server.address();
    let asha = register(address, ASHA)["tokens"].clone();
    let ravi = register(address, RAVI)["tokens"].clone();
    let both = [spawn(address, &asha), spawn(address, &asha)];
    let mut replies = both.map(|deletion| deletion.join().unwrap());
    replies.sort_by_key(|reply| status(reply));
    assert_deleted(&replies[0]);
    assert_code(&replies[1], 401, "UNAUTHENTICATED");

    let reply = with_token(address, "POST /api/v1/auth/logout", access(&ravi));
    assert_eq!(status(&reply), 204, "{reply}");
    let before = stored(&db).await;
    let reply = delete(address, &ravi, PASSWORD);
    assert_code(&reply, 401, "UNAUTHENTICATED");
    assert_eq!(stored(&db).await, before);
    assert_eq!(db.column(USERS).await, [RAVI]);
    server.kill();
    db.unused().await;
}
