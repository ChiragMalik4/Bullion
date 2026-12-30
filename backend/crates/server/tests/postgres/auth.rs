//! Registration and `/me` with the real program: real hashes, keys, tokens and database.

use std::net::SocketAddr;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use domain::NOTICE_VERSION;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::common::{Running, send};
use super::relay::{Line, Relay};
use super::{Db, body};

pub(super) const PASSWORD: &str = "kept-secret password";
const USERS: &str = "SELECT lower(email) FROM users ORDER BY 1";

fn register(server: SocketAddr, email: &str) -> String {
    post(server, "/api/v1/auth/register", &registration(email))
}

pub(super) fn registration(email: &str) -> Value {
    json!({
        "email": email,
        "password": PASSWORD,
        "display_name": "Kept-Secret",
        "adult_declaration": true,
        "notice_version": NOTICE_VERSION,
    })
}

pub(super) fn post(server: SocketAddr, path: &str, body: &Value) -> String {
    let body = body.to_string();
    let length = body.len();
    let headers = format!("Content-Type: application/json\r\nContent-Length: {length}\r\n");
    send(server, &format!("POST {path}"), &headers, &body)
}

fn me(server: SocketAddr, token: &str) -> String {
    with_token(server, "GET /api/v1/me", token)
}

pub(super) fn with_token(server: SocketAddr, first: &str, token: &str) -> String {
    let header = format!("Authorization: Bearer {token}\r\n");
    send(server, first, &header, "")
}

/// In another thread, because the reply takes long.
fn spawn(work: impl FnOnce() -> String + Send + 'static) -> JoinHandle<String> {
    thread::spawn(work)
}

pub(super) fn status(reply: &str) -> u16 {
    reply[9..12].parse().unwrap()
}

pub(super) fn assert_code(reply: &str, expected: u16, code: &str) {
    assert_eq!(status(reply), expected, "{reply}");
    assert_eq!(body(reply)["code"], code, "{reply}");
}

/// The answer to a registration that must succeed.
fn registered(server: &Running, email: &str) -> Value {
    let reply = register(server.address(), email);
    assert_eq!(status(&reply), 201, "{reply}");
    body(&reply)
}

fn token(registration: &Value) -> String {
    let token = &registration["tokens"]["access_token"];
    token.as_str().unwrap().to_owned()
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_user_registers_and_is_still_signed_in_after_a_restart(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[("LOG_LEVEL", "trace"), ("LOG_FORMAT", "json")]);
    let answer = registered(&server, "Kept-Secret@Example.com");
    let access = token(&answer);
    let refresh = answer["tokens"]["refresh_token"].as_str().unwrap();

    // PostgreSQL calculates the hash of the 43 characters itself. The password is only there
    // as a hash with the approved costs.
    let stored = "SELECT concat_ws(' ', encode(token_hash, 'hex'), left(password_hash, 30),
                      p.cash_balance_paise, (SELECT sum(amount_paise) FROM cash_ledger_entries),
                      w.name, l.action)
                  FROM refresh_tokens t JOIN auth_sessions s ON s.id = t.session_id
                  JOIN users u ON u.id = s.user_id JOIN accounts a ON a.user_id = u.id
                  JOIN portfolios p ON p.account_id = a.id JOIN watchlists w ON w.user_id = u.id
                  JOIN audit_log l ON l.actor_user_id = u.id";
    let hash = "SELECT encode(sha256(convert_to($1, 'UTF8')), 'hex')";
    let hash: String = sqlx::query_scalar(hash)
        .bind(refresh)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    let stored = db.column(stored).await;
    let [stored] = &stored[..] else {
        panic!("not exactly one user: {stored:?}");
    };
    assert!(
        stored.starts_with(&format!("{hash} $argon2id$v=19$m=")),
        "{stored}"
    );
    let end = "100000000 100000000 Watchlist USER_REGISTERED";
    assert!(stored.ends_with(end), "{stored}");

    let reply = me(server.address(), &access);
    assert_eq!((status(&reply), &body(&reply)), (200, &answer["user"]));
    let first = server.kill();

    // The key is the same, so the token still works.
    let server = db.start(&[("LOG_LEVEL", "trace")]);
    let reply = me(server.address(), &access);
    assert_eq!((status(&reply), &body(&reply)), (200, &answer["user"]));
    // One other character in the signature.
    let mut altered = access.clone();
    let last = if altered.ends_with('A') { 'Q' } else { 'A' };
    altered.pop();
    altered.push(last);
    assert_code(&me(server.address(), &altered), 401, "UNAUTHENTICATED");
    assert_code(&me(server.address(), refresh), 401, "UNAUTHENTICATED");
    let second = server.kill();

    // With another key, it was never valid.
    let other = "AgECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
    let server = db.start(&[("ACCESS_TOKEN_SIGNING_KEY", other)]);
    assert_code(&me(server.address(), &access), 401, "UNAUTHENTICATED");
    server.kill();

    for log in [first, second] {
        let lower = log.to_lowercase();
        assert!(lower.contains("/api/v1/me"), "{log}");
        for secret in ["kept-secret", "argon2id"] {
            assert!(!lower.contains(secret), "{secret}: {log}");
        }
        for secret in [&access, refresh, &hash, &altered] {
            assert!(!log.contains(secret), "{log}");
        }
    }
    db.unused().await;
}

/// Nobody is asked again, and the record of what they accepted stays (M6-14).
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_user_of_an_earlier_notice_still_signs_in(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[]);
    let mut request = registration("asha@example.com");
    request["notice_version"] = json!("draft-2");
    let reply = post(server.address(), "/api/v1/auth/register", &request);
    assert_code(&reply, 422, "VALIDATION_FAILED");
    let expected = json!([{ "field": "notice_version", "code": "NOT_CURRENT" }]);
    assert_eq!(body(&reply)["errors"], expected);
    assert!(db.column(USERS).await.is_empty());

    registered(&server, "asha@example.com");
    db.run("UPDATE users SET notice_version = 'draft-2', notice_accepted_at = '2026-12-30 10:00Z'")
        .await;
    let record = "SELECT concat_ws(' ', notice_version, notice_accepted_at) FROM users";
    let before = db.column(record).await;
    assert!(before[0].starts_with("draft-2 2026-12-30"), "{before:?}");
    let login = json!({ "email": "asha@example.com", "password": PASSWORD });
    let reply = post(server.address(), "/api/v1/auth/login", &login);
    assert_eq!(status(&reply), 200, "{reply}");
    assert_eq!(db.column(record).await, before);
    server.kill();
    db.unused().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn of_eight_registrations_at_once_one_succeeds(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[]);
    let address = server.address();
    let emails = [
        "asha@example.com",
        "Asha@example.com",
        "ASHA@EXAMPLE.COM",
        "ashA@Example.com",
    ];
    let requests: Vec<_> = emails
        .into_iter()
        .cycle()
        .take(8)
        .map(|email| spawn(move || register(address, email)))
        .collect();
    let mut statuses = Vec::new();
    for request in requests {
        let reply = request.join().unwrap();
        if status(&reply) != 201 {
            assert_code(&reply, 409, "EMAIL_ALREADY_REGISTERED");
        }
        statuses.push(status(&reply));
    }
    assert_eq!(statuses.iter().filter(|s| **s == 201).count(), 1);
    assert_eq!(db.column(USERS).await, ["asha@example.com"]);
    server.kill();
    db.unused().await;
}

/// The client gets the same answer in both cases, and the server never tries again itself.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_unknown_outcome_is_resolved_only_by_the_user(pool: PgPool) {
    let db = Db::new(pool);
    let relay = Relay::to(&db.port);
    let server = db.start(&[("DATABASE_PORT", &relay.port)]);
    for (line, email, is_stored) in [
        (Line::LosesCommit, "asha@example.com", false),
        (Line::LosesAnswer, "ravi@example.com", true),
    ] {
        relay.set(line);
        let reply = register(server.address(), email);
        assert_code(&reply, 503, "COMMIT_OUTCOME_UNKNOWN");
        assert!(!reply.to_lowercase().contains("retry-after"), "{reply}");
        relay.set(Line::Works);
        // Longer than a repetition would take.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let is_there = db.column(USERS).await.contains(&email.to_owned());
        assert_eq!(is_there, is_stored, "{line:?}");
        let again = register(server.address(), email);
        if is_stored {
            assert_code(&again, 409, "EMAIL_ALREADY_REGISTERED");
        } else {
            assert_eq!(status(&again), 201, "{again}");
        }
    }
    let users = ["asha@example.com", "ravi@example.com"];
    assert_eq!(db.column(USERS).await, users);
    server.kill();
    relay.set(Line::Closed);
    db.unused().await;
}

/// Every connection for transactions waits, then also every one for reads.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn slow_registrations_and_reads_do_not_stop_the_rest(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[]);
    let address = server.address();
    let user = token(&registered(&server, "asha@example.com"));

    let mut block = db.pool.begin().await.unwrap();
    let lock = sqlx::query("LOCK TABLE watchlists IN ACCESS EXCLUSIVE MODE");
    lock.execute(&mut *block).await.unwrap();
    let requests: Vec<_> = (0..6)
        .map(|number| spawn(move || register(address, &format!("user{number}@example.com"))))
        .collect();
    let waiting = "SELECT pid::text FROM pg_locks
                   WHERE relation = 'watchlists'::regclass AND NOT granted";
    let start = Instant::now();
    while db.column(waiting).await.len() < 6 {
        assert!(start.elapsed() < Duration::from_secs(5), "they do not wait");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let start = Instant::now();
    let reply = me(address, &user);
    assert_eq!(status(&reply), 200, "{reply}");
    assert_eq!(status(&server.send("GET /ready", "")), 200);
    assert!(start.elapsed() < Duration::from_secs(1));
    for request in requests {
        let reply = request.join().unwrap();
        assert_code(&reply, 503, "SERVICE_UNAVAILABLE");
        assert!(reply.contains("retry-after: 5\r\n"), "{reply}");
    }
    block.rollback().await.unwrap();
    assert_eq!(db.column(USERS).await, ["asha@example.com"]);

    let mut block = db.pool.begin().await.unwrap();
    let lock = sqlx::query("LOCK TABLE users IN ACCESS EXCLUSIVE MODE");
    lock.execute(&mut *block).await.unwrap();
    let start = Instant::now();
    let requests: Vec<_> = (0..4)
        .map(|_| {
            let user = user.clone();
            spawn(move || me(address, &user))
        })
        .collect();
    // Longer than the pause between two checks of the database.
    while start.elapsed() < Duration::from_secs(7) {
        assert_eq!(status(&server.send("GET /ready", "")), 200);
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    for request in requests {
        assert_code(&request.join().unwrap(), 503, "SERVICE_UNAVAILABLE");
    }
    block.rollback().await.unwrap();
    let start = Instant::now();
    assert_eq!(status(&me(address, &user)), 200);
    assert!(start.elapsed() < Duration::from_secs(1));
    server.kill();
    db.unused().await;
}

/// The eleventh request of a minute, although each claims to come from somewhere else.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_client_cannot_escape_its_limit_with_a_header(pool: PgPool) {
    let db = Db::new(pool);
    let server = db.start(&[]);
    for number in 1..=11 {
        let headers = format!(
            "Content-Type: application/json\r\nContent-Length: 2\r\n\
             X-Forwarded-For: 192.0.2.{number}\r\n"
        );
        let first = "POST /api/v1/auth/register";
        let reply = send(server.address(), first, &headers, "{}");
        if number <= 10 {
            assert_code(&reply, 422, "VALIDATION_FAILED");
        } else {
            assert_code(&reply, 429, "RATE_LIMITED");
        }
    }
    let log = server.kill();
    assert_eq!(log.matches("proxies are not supported").count(), 1, "{log}");
    assert!(!log.contains("192.0.2."), "{log}");
    db.unused().await;
}
