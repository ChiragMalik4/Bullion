//! The clean-up of the real program. Its first run comes after a minute, and nothing can change
//! that, so these tests take as long.

use std::time::{Duration, Instant};

use serde_json::Value;
use sqlx::PgPool;
use tokio::time::sleep;

use super::Db;
use super::common::Running;

/// Nothing may have happened yet.
const TOO_EARLY: Duration = Duration::from_secs(45);
/// It must have happened.
const LATE: Duration = Duration::from_secs(90);

/// Two users. The first has an old and a young record of every kind, the second only young ones.
/// Each ID ends in 1 if the record is old.
const STORED: &str = "
    INSERT INTO users SELECT id, name || '@example.com', NULL, '$argon2id$x', name, now(),
           'draft-3', now(), now() FROM (VALUES
        ('00000000-0000-4000-8000-00000000000a'::uuid, 'asha'),
        ('00000000-0000-4000-8000-00000000000b'::uuid, 'ravi')) AS u (id, name);
    INSERT INTO auth_sessions VALUES
        ('00000000-0000-4000-8000-0000000000c1', '00000000-0000-4000-8000-00000000000a',
         now() - interval '90 days', now() - interval '8 days', NULL,
         now() - interval '38 days', NULL, NULL),
        ('00000000-0000-4000-8000-0000000000c2', '00000000-0000-4000-8000-00000000000a',
         now() - interval '90 days', now() - interval '6 days', NULL,
         now() - interval '36 days', NULL, NULL),
        ('00000000-0000-4000-8000-0000000000d2', '00000000-0000-4000-8000-00000000000b',
         now() - interval '90 days', now() + interval '1 day', NULL,
         now() - interval '29 days', NULL, NULL);
    INSERT INTO refresh_tokens VALUES
        ('00000000-0000-4000-8000-0000000000e1', '00000000-0000-4000-8000-0000000000c1',
         sha256('1'), now() - interval '90 days', now() - interval '31 days'),
        ('00000000-0000-4000-8000-0000000000f1', '00000000-0000-4000-8000-0000000000c1',
         sha256('2'), now() - interval '38 days', NULL),
        ('00000000-0000-4000-8000-0000000000e2', '00000000-0000-4000-8000-0000000000d2',
         sha256('3'), now() - interval '90 days', now() - interval '29 days'),
        ('00000000-0000-4000-8000-0000000000f2', '00000000-0000-4000-8000-0000000000d2',
         sha256('4'), now() - interval '29 days', NULL);
    INSERT INTO email_codes SELECT id, user_id, 'VERIFY_EMAIL', sha256('x'), now() - age, now()
    FROM (VALUES
        ('00000000-0000-4000-8000-0000000000a1'::uuid,
         '00000000-0000-4000-8000-00000000000a'::uuid, interval '8 days'),
        ('00000000-0000-4000-8000-0000000000a2', '00000000-0000-4000-8000-00000000000b',
         interval '6 days')) AS c (id, user_id, age);
    INSERT INTO wrong_email_codes SELECT id, user_id, 'VERIFY_EMAIL', now() - age FROM (VALUES
        ('00000000-0000-4000-8000-0000000000b1'::uuid,
         '00000000-0000-4000-8000-00000000000a'::uuid, interval '8 days'),
        ('00000000-0000-4000-8000-0000000000b2', '00000000-0000-4000-8000-00000000000b',
         interval '6 days')) AS w (id, user_id, age);
    INSERT INTO audit_log VALUES
        ('00000000-0000-4000-8000-0000000000aa', '00000000-0000-4000-8000-00000000000a',
         'SESSION_REVOKED', 'req_x', now(), '00000000-0000-4000-8000-0000000000c1')";

/// The ends of their IDs.
const RECORDS: &str = "SELECT right(id::text, 2) FROM (
    SELECT id FROM auth_sessions UNION ALL SELECT id FROM refresh_tokens UNION ALL
    SELECT id FROM email_codes UNION ALL SELECT id FROM wrong_email_codes) r ORDER BY 1";

const ALL: [&str; 11] = [
    "a1", "a2", "b1", "b2", "c1", "c2", "d2", "e1", "e2", "f1", "f2",
];
const YOUNG: [&str; 6] = ["a2", "b2", "c2", "d2", "e2", "f2"];

async fn store(db: &Db) {
    sqlx::raw_sql(STORED).execute(&db.pool).await.unwrap();
}

/// Checks that nothing happens too early, and then waits until only these are left.
async fn wait_for(db: &Db, start: Instant, expected: &[&str]) {
    sleep(TOO_EARLY.saturating_sub(start.elapsed())).await;
    assert_eq!(db.column(RECORDS).await, ALL, "too early");
    loop {
        let records = db.column(RECORDS).await;
        if records == expected {
            break;
        }
        assert!(start.elapsed() < LATE, "these are left: {records:?}");
        sleep(Duration::from_millis(200)).await;
    }
    assert!(start.elapsed() >= Duration::from_secs(60));
}

/// The lines about the clean-up, and none of them with something private.
fn lines(stdout: &str) -> Vec<Value> {
    for private in ["00000000-0000", "example.com", "asha", "req_x"] {
        assert!(!stdout.contains(private), "{private}: {stdout}");
    }
    let lines = stdout.lines().map(|l| serde_json::from_str(l).unwrap());
    lines
        .filter(|line: &Value| line["message"] == "clean-up finished")
        .collect()
}

fn is_ready(server: &Running) -> bool {
    let reply = server.send("GET /ready", "");
    reply.starts_with("HTTP/1.1 200 OK\r\n")
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_first_run_removes_what_is_old_after_a_minute(pool: PgPool) {
    let db = Db::new(pool);
    store(&db).await;
    let start = Instant::now();
    let mut server = db.start(&[("LOG_FORMAT", "json"), ("LOG_LEVEL", "debug")]);
    wait_for(&db, start, &YOUNG).await;
    server.wait_for("clean-up finished");
    assert!(is_ready(&server));
    let lines = lines(&server.kill());
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line = &lines[0];
    assert_eq!(line["level"], "INFO");
    for name in ["used_tokens", "sessions", "codes", "wrong_codes"] {
        assert_eq!(line[name], 1, "{name}: {line}");
    }
    assert_eq!((&line["failed"], &line["left"]), (&"".into(), &"".into()));
    // No entry about the clean-up, and the old one has lost only its session.
    let entries = "SELECT action || ' ' || right(actor_user_id::text, 1) || ' ' || request_id
                       || ' ' || coalesce(session_id::text, 'none') FROM audit_log";
    assert_eq!(db.column(entries).await, ["SESSION_REVOKED a req_x none"]);
    db.unused().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_failure_stops_neither_the_other_kinds_nor_the_server(pool: PgPool) {
    let db = Db::new(pool);
    store(&db).await;
    db.run("REVOKE EXECUTE ON FUNCTION clean_up_refresh_tokens FROM bullion_app")
        .await;
    let start = Instant::now();
    let mut server = db.start(&[("LOG_FORMAT", "json")]);
    // The old session still has its used token.
    let left = ["a2", "b2", "c1", "c2", "d2", "e1", "e2", "f1", "f2"];
    wait_for(&db, start, &left).await;
    server.wait_for("clean-up finished");
    assert!(is_ready(&server));
    let lines = lines(&server.kill());
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line = &lines[0];
    assert_eq!(
        (&line["level"], &line["failed"]),
        (&"WARN".into(), &"used_tokens".into())
    );
    assert_eq!(
        (&line["codes"], &line["wrong_codes"]),
        (&1.into(), &1.into())
    );
    assert_eq!(db.column(RECORDS).await, left);
    db.unused().await;
}

/// Only Unix can send the signal. What follows it is tested everywhere, in `cleanup`.
#[cfg(unix)]
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_server_stops_in_time_during_a_clean_up(pool: PgPool) {
    use super::relay::{Line, Relay};

    let db = Db::new(pool);
    store(&db).await;
    let relay = Relay::to(&db.port);
    let server = db.start(&[("DATABASE_PORT", &relay.port), ("LOG_FORMAT", "json")]);
    // The first commit from now on is that of the clean-up.
    relay.set(Line::HoldsAnswer);
    let start = Instant::now();
    while relay.line() != Line::Held {
        assert!(start.elapsed() < LATE, "no clean-up");
        sleep(Duration::from_millis(50)).await;
    }
    let stop = Instant::now();
    let sent = std::process::Command::new("kill")
        .args(["-TERM", &server.id().to_string()])
        .status();
    assert!(sent.unwrap().success());
    let (code, stdout, stderr) = server.wait();
    assert_eq!((code, stderr.as_str()), (Some(0), ""), "{stdout}");
    assert!(
        stop.elapsed() < Duration::from_secs(3),
        "{:?}",
        stop.elapsed()
    );
    assert!(lines(&stdout).is_empty(), "{stdout}");
    relay.set(Line::Closed);
    db.unused().await;
    // The batch that was on its way, and no other.
    let left = ["a1", "a2", "b1", "b2", "c1", "c2", "d2", "e2", "f1", "f2"];
    assert_eq!(db.column(RECORDS).await, left);
}
