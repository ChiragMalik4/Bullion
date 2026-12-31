//! Whose session an entry of the audit log may name, and what becomes of the entry when the
//! session or the user goes. Statements are sent directly.

use sqlx::PgPool;
use sqlx::migrate::Migrator;

use super::deletion::{STORED, delete, dump, hash_of, id, of};
use super::{Access, FORBIDDEN, column, run};

const CHECK: &str = "23514";
const FOREIGN_KEY: &str = "23503";

/// Session 1 is live and session 2 has ended long ago, with an entry in the audit log.
async fn store_two(pool: &PgPool) {
    let old = "UPDATE auth_sessions SET created_at = now() - interval '50 days',
                   last_used_at = now() - interval '49 days',
                   expires_at = now() - interval '19 days' WHERE id = id(2)";
    for letter in ['a', 'b'] {
        run(pool, &of(letter, STORED)).await.unwrap();
        run(pool, &of(letter, old)).await.unwrap();
    }
}

fn entry(actor: &str, session: &str) -> String {
    let sql = format!(
        "INSERT INTO audit_log (id, actor_user_id, session_id, action, request_id, created_at)
         VALUES (gen_random_uuid(), {actor}, {session}, 'SESSION_REVOKED', 'req_1', now())"
    );
    // Those of the other user are written in full.
    of(
        'a',
        &sql.replace("other(1)", "'bbbbbbbb-0000-7000-8000-000000000001'::uuid"),
    )
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_entry_names_only_a_session_of_its_user(pool: PgPool) {
    store_two(&pool).await;
    let server = Access::new(&pool).as_server(&pool).await;
    let refused = |code: &str| Err(code.to_owned());
    for (what, actor, session, expected) in [
        ("own session", "id(1)", "id(1)", Ok(1)),
        ("own session that has ended", "id(1)", "id(2)", Ok(1)),
        (
            "session of another user",
            "id(1)",
            "other(1)",
            refused(FOREIGN_KEY),
        ),
        (
            "own session for another user",
            "other(1)",
            "id(1)",
            refused(FOREIGN_KEY),
        ),
        ("no user", "NULL", "id(1)", refused(CHECK)),
        ("unknown session", "id(1)", "id(9)", refused(FOREIGN_KEY)),
        ("no session", "id(1)", "NULL", Ok(1)),
    ] {
        for pool in [&server, &pool] {
            let result = run(pool, &entry(actor, session)).await;
            assert_eq!(result, expected, "{what}");
        }
    }
    let before = dump(&pool).await;
    for (sql, code) in [
        (
            "UPDATE audit_log SET session_id = id(3) WHERE id = id(2)",
            FOREIGN_KEY,
        ),
        (
            "UPDATE audit_log SET actor_user_id = other(1) WHERE id = id(2)",
            FOREIGN_KEY,
        ),
        (
            "UPDATE audit_log SET actor_user_id = NULL WHERE id = id(2)",
            CHECK,
        ),
        (
            "UPDATE auth_sessions SET user_id = other(1) WHERE id = id(2)",
            FOREIGN_KEY,
        ),
        (
            "UPDATE auth_sessions SET id = id(8) WHERE id = id(2)",
            FOREIGN_KEY,
        ),
        // Only an entry without a user has no request.
        (
            "UPDATE audit_log SET request_id = NULL WHERE id = id(1)",
            CHECK,
        ),
    ] {
        let other = "'bbbbbbbb-0000-7000-8000-000000000001'::uuid";
        let sql = of('a', &sql.replace("other(1)", other));
        assert_eq!(run(&pool, &sql).await, refused(code), "{sql}");
        assert_eq!(run(&server, &sql).await, refused(FORBIDDEN), "{sql}");
    }
    assert_eq!(dump(&pool).await, before);
    server.close().await;
}

/// First the clean-up removes the session, and later the user leaves.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_entry_outlives_its_session_and_loses_its_user_later(pool: PgPool) {
    for is_cleaned in [true, false] {
        run(&pool, "TRUNCATE users, accounts, audit_log CASCADE")
            .await
            .unwrap();
        store_two(&pool).await;
        let server = Access::new(&pool).as_server(&pool).await;
        let before = dump(&pool).await;
        if is_cleaned {
            let removed: i64 = sqlx::query_scalar("SELECT clean_up_sessions()")
                .fetch_one(&server)
                .await
                .unwrap();
            assert_eq!(removed, 2);
            // Only the ID of the session has gone. Every other value is as it was.
            let mut expected = before["audit_log"].clone();
            for row in &mut expected {
                row["session_id"] = serde_json::Value::Null;
            }
            assert_eq!(dump(&pool).await["audit_log"], expected);
            assert_ne!(before["audit_log"], expected);
        }
        let deleted = delete(&server, id('a', 1), id('a', 1), &hash_of('a')).await;
        assert_eq!(deleted, Ok("DELETED".to_owned()));
        let entries = "
            SELECT concat_ws(' ', action, coalesce(left(actor_user_id::text, 1), '-'),
                             CASE WHEN session_id IS NULL THEN '-' ELSE 'session' END,
                             coalesce(request_id, '-'))
            FROM audit_log ORDER BY 1";
        let session = if is_cleaned { "-" } else { "session" };
        let mut expected = vec![
            "ACCOUNT_DELETED - - -".to_owned(),
            "EMAIL_VERIFIED - - -".to_owned(),
            "EMAIL_VERIFIED b - req_3_bbbbbbbb".to_owned(),
            "SESSION_REVOKED - - -".to_owned(),
            format!("SESSION_REVOKED b {session} req_2_bbbbbbbb"),
            "USER_REGISTERED - - -".to_owned(),
            "USER_REGISTERED b - req_1_bbbbbbbb".to_owned(),
        ];
        expected.sort_unstable();
        let mut entries = column(&pool, entries).await;
        entries.sort_unstable();
        assert_eq!(entries, expected);
        server.close().await;
    }
}

// The migration

/// The database as M6 left it, with two users.
async fn before_the_migration(pool: &PgPool) -> Migrator {
    let mut before = sqlx::migrate!("../../migrations");
    before.migrations.to_mut().truncate(6);
    before.run(pool).await.unwrap();
    store_two(pool).await;
    sqlx::migrate!("../../migrations")
}

/// Every constraint, index, column, function and right.
const SCHEMA: &str = "
    SELECT concat_ws(' ', conrelid::regclass, conname, convalidated, pg_get_constraintdef(oid))
        FROM pg_constraint WHERE connamespace = 'public'::regnamespace
    UNION ALL SELECT indexdef FROM pg_indexes WHERE schemaname = 'public'
    UNION ALL SELECT concat_ws(' ', attrelid::regclass, attname, atttypid::regtype, attnotnull, attacl)
        FROM pg_attribute a JOIN pg_class c ON c.oid = attrelid
        WHERE c.relnamespace = 'public'::regnamespace AND attnum > 0
    UNION ALL SELECT concat_ws(' ', oid::regprocedure, proacl) FROM pg_proc
        WHERE pronamespace = 'public'::regnamespace
    ORDER BY 1";

#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn the_migration_changes_no_record(pool: PgPool) {
    let migrator = before_the_migration(&pool).await;
    let mut before = dump(&pool).await;
    assert_eq!(before["_sqlx_migrations"].len(), 6);
    migrator.run(&pool).await.unwrap();
    let mut after = dump(&pool).await;
    let applied = after.remove("_sqlx_migrations").unwrap();
    assert_eq!(applied.len(), 7);
    before.remove("_sqlx_migrations");
    assert_eq!(after, before);
}

/// An older entry that nobody could assign to a user stops the migration. Nothing is repaired
/// or removed: the owner of the project decides.
#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn an_entry_that_does_not_fit_stops_the_migration(pool: PgPool) {
    let migrator = before_the_migration(&pool).await;
    let records = dump(&pool).await;
    let schema = column(&pool, SCHEMA).await;
    for (what, actor, session, code) in [
        ("no user", "NULL", "id(1)", CHECK),
        ("session of another user", "id(1)", "other(1)", FOREIGN_KEY),
        ("missing session", "id(1)", "id(9)", FOREIGN_KEY),
    ] {
        run(&pool, &entry(actor, session)).await.unwrap();
        let before = dump(&pool).await;
        assert_ne!(before, records);
        let error = migrator.run(&pool).await.unwrap_err();
        let sqlx::migrate::MigrateError::ExecuteMigration(error, 7) = error else {
            panic!("{what}: {error}");
        };
        let found = error
            .as_database_error()
            .unwrap()
            .code()
            .unwrap()
            .into_owned();
        assert_eq!(found, code, "{what}");
        assert_eq!(dump(&pool).await, before, "{what}");
        assert_eq!(column(&pool, SCHEMA).await, schema, "{what}");
        let remove = "DELETE FROM audit_log WHERE request_id = 'req_1'";
        assert_eq!(run(&pool, remove).await, Ok(1));
    }
    // Without such an entry, the same database can be migrated.
    assert_eq!(dump(&pool).await, records);
    migrator.run(&pool).await.unwrap();
}
